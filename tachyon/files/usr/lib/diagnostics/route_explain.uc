#!/usr/bin/env ucode

// ─── Tachyon Route Decision Explainer ─────────────────────────────────────────
//
// Traces the complete packet lifecycle and routing decision pipeline:
//   Client IP/MAC
//   → Device Section & Profiles
//   → Domain / IP Classification
//   → UCI Section & Rule Matching
//   → DNS Resolution Decision (FakeIP vs Tachyon DNS vs Direct)
//   → nftables Interception & fwmark (inet TachyonTable)
//   → Policy Routing Table (table 100 / ip rule)
//   → Core Engine (tachyon-core)
//   → Outbound Group & Selected Node
//
// Provides machine-readable structured JSON and rich human-readable/AI explanations.

let fs = require("fs");
let common = require("core.common");
let constants = require("core.constants");
let exec = require("core.exec");
let core_ip = require("core.ip");
let uci_core = require("core.uci");
let connections = require("config.connections");
let runtime_rulesets = null;
function get_runtime_rulesets() {
    if (runtime_rulesets == null)
        runtime_rulesets = require("tachyon_core.rulesets");
    return runtime_rulesets;
}

const CONFIG_NAME = getenv("TACHYON_CONFIG_NAME") || constants.TACHYON_CONFIG_NAME || "tachyon";
const LIB_DIR = getenv("TACHYON_LIB") || "/usr/lib/tachyon";
const NFT_TABLE_NAME = getenv("NFT_TABLE_NAME") || constants.NFT_TABLE_NAME || "TachyonTable";
const RT_TABLE_NAME = getenv("RT_TABLE_NAME") || constants.RT_TABLE_NAME || "tachyon";
const NFT_FAKEIP_MARK = getenv("NFT_FAKEIP_MARK") || constants.NFT_FAKEIP_MARK || "0x04000000";
const CORE_TPROXY_INBOUND_PORT = getenv("TACHYON_CORE_TPROXY_INBOUND_PORT") || getenv("CORE_TPROXY_INBOUND_PORT") || constants.TACHYON_CORE_TPROXY_INBOUND_PORT || constants.CORE_TPROXY_INBOUND_PORT || "1602";

let as_string = common.as_string;

// ─── IPv4 / IPv6 Subnet Helpers ──────────────────────────────────────────────

function ipv4_to_int(ip_str) {
    let parts = split(as_string(ip_str), ".");
    if (length(parts) != 4) return null;
    let a = int(parts[0]);
    let b = int(parts[1]);
    let c = int(parts[2]);
    let d = int(parts[3]);
    if (a < 0 || a > 255 || b < 0 || b > 255 || c < 0 || c > 255 || d < 0 || d > 255) return null;
    return (a * 16777216) + (b * 65536) + (c * 256) + d;
}

function ipv4_in_cidr(ip_str, cidr_str) {
    cidr_str = trim(as_string(cidr_str));
    let slash = index(cidr_str, "/");
    let net_ip = slash >= 0 ? substr(cidr_str, 0, slash) : cidr_str;
    let mask_bits = slash >= 0 ? int(substr(cidr_str, slash + 1)) : 32;
    if (mask_bits < 0 || mask_bits > 32) return false;

    let ip_num = ipv4_to_int(ip_str);
    let net_num = ipv4_to_int(net_ip);
    if (ip_num == null || net_num == null) return false;
    if (mask_bits == 0) return true;

    let shift = 32 - mask_bits;
    let div = 1;
    for (let i = 0; i < shift; i++) {
        div = div * 2;
    }
    return int(ip_num / div) == int(net_num / div);
}

function is_private_ipv4(ip_str) {
    if (!core_ip.valid_ipv4(ip_str, false, false)) return false;
    let priv_ranges = [
        "127.0.0.0/8",
        "10.0.0.0/8",
        "172.16.0.0/12",
        "192.168.0.0/16",
        "169.254.0.0/16",
        "224.0.0.0/4",
        "240.0.0.0/4",
        "0.0.0.0/8"
    ];
    for (let cidr in priv_ranges) {
        if (ipv4_in_cidr(ip_str, cidr)) return true;
    }
    return false;
}

function is_fakeip_ipv4(ip_str) {
    return ipv4_in_cidr(ip_str, "198.18.0.0/15");
}

function expand_ipv6_groups(ip_str) {
    let clean = lc(trim(as_string(ip_str)));
    let zone = index(clean, "%");
    if (zone >= 0)
        clean = substr(clean, 0, zone);
    if (!core_ip.valid_ipv6(clean))
        return null;

    let halves = split(clean, "::");
    if (length(halves) > 2)
        return null;

    let parse_side = function(part) {
        let out = [];
        if (part == "")
            return out;
        for (let seg in split(part, ":")) {
            if (seg == "" || !match(seg, /^[0-9a-f]{1,4}$/))
                return null;
            push(out, int(seg, 16));
        }
        return out;
    };

    let left = parse_side(halves[0]);
    if (left == null)
        return null;

    if (length(halves) == 1)
        return length(left) == 8 ? left : null;

    let right = parse_side(halves[1]);
    if (right == null)
        return null;
    let missing = 8 - length(left) - length(right);
    if (missing < 0)
        return null;

    let groups = [];
    for (let v in left)
        push(groups, v);
    for (let i = 0; i < missing; i++)
        push(groups, 0);
    for (let v in right)
        push(groups, v);
    return length(groups) == 8 ? groups : null;
}

function ipv6_in_cidr(ip_str, cidr_str) {
    cidr_str = trim(as_string(cidr_str));
    let slash = index(cidr_str, "/");
    let net_ip = slash >= 0 ? substr(cidr_str, 0, slash) : cidr_str;
    let mask_bits = slash >= 0 ? int(substr(cidr_str, slash + 1)) : 128;
    if (mask_bits < 0 || mask_bits > 128)
        return false;

    let ip_groups = expand_ipv6_groups(ip_str);
    let net_groups = expand_ipv6_groups(net_ip);
    if (ip_groups == null || net_groups == null)
        return false;
    if (mask_bits == 0)
        return true;

    let full_groups = int(mask_bits / 16);
    for (let i = 0; i < full_groups; i++) {
        if (ip_groups[i] != net_groups[i])
            return false;
    }

    let rem = mask_bits % 16;
    if (rem > 0) {
        let shift = 16 - rem;
        let div = 1;
        for (let i = 0; i < shift; i++)
            div = div * 2;
        if (int(ip_groups[full_groups] / div) != int(net_groups[full_groups] / div))
            return false;
    }
    return true;
}

function is_fakeip_ipv6(ip_str, cidr_str) {
    let range = trim(as_string(cidr_str || ""));
    if (range == "")
        range = "fc00::/18";
    return ipv6_in_cidr(ip_str, range);
}

function is_private_ipv6(ip_str) {
    ip_str = lc(trim(as_string(ip_str)));
    if (!core_ip.valid_ipv6(ip_str)) return false;
    if (ip_str == "::" || ip_str == "::1") return true;
    if (substr(ip_str, 0, 4) == "fe80" || substr(ip_str, 0, 2) == "ff") return true;
    if (substr(ip_str, 0, 2) == "fc" || substr(ip_str, 0, 2) == "fd") return true;
    return false;
}

function is_private_ip(ip_str) {
    return is_private_ipv4(ip_str) || is_private_ipv6(ip_str);
}

// ─── Target Extraction & Normalization ────────────────────────────────────────

function normalize_target_input(raw_target) {
    let t = trim(as_string(raw_target));
    if (t == "") return { host: "", port: 0, proto: "tcp" };

    let proto = "tcp";
    let port = 0;

    // Strip scheme if present (e.g. https://domain.com:8443/path)
    let scheme_idx = index(t, "://");
    if (scheme_idx >= 0) {
        let scheme = lc(substr(t, 0, scheme_idx));
        if (scheme == "http") { port = 80; proto = "tcp"; }
        else if (scheme == "https") { port = 443; proto = "tcp"; }
        else if (scheme == "dns") { port = 53; proto = "udp"; }
        t = substr(t, scheme_idx + 3);
    }

    // Strip path and query if present
    let slash_idx = index(t, "/");
    if (slash_idx >= 0) {
        t = substr(t, 0, slash_idx);
    }
    let query_idx = index(t, "?");
    if (query_idx >= 0) {
        t = substr(t, 0, query_idx);
    }

    // Extract port from host:port if not IPv6
    if (index(t, "[") == 0) {
        let close_bracket = index(t, "]");
        if (close_bracket > 0) {
            let host_part = substr(t, 1, close_bracket - 1);
            let rest = substr(t, close_bracket + 1);
            if (index(rest, ":") == 0) {
                let p = int(substr(rest, 1));
                if (p > 0 && p <= 65535) port = p;
            }
            t = host_part;
        }
    } else {
        let colon_idx = index(t, ":");
        if (colon_idx > 0 && index(substr(t, colon_idx + 1), ":") < 0) {
            let p = int(substr(t, colon_idx + 1));
            if (p > 0 && p <= 65535) port = p;
            t = substr(t, 0, colon_idx);
        }
    }

    // Strip leading wildcard *. or .
    if (substr(t, 0, 2) == "*.") {
        t = substr(t, 2);
    } else if (substr(t, 0, 1) == ".") {
        t = substr(t, 1);
    }

    // Strip trailing dot
    if (length(t) > 0 && substr(t, length(t) - 1, 1) == ".") {
        t = substr(t, 0, length(t) - 1);
    }

    t = lc(t);
    return { host: t, port: port, proto: proto };
}

// ─── Domain Pattern Matchers ──────────────────────────────────────────────────

function domain_matches_exact(target_domain, pattern) {
    target_domain = lc(trim(as_string(target_domain)));
    pattern = lc(trim(as_string(pattern)));
    if (substr(pattern, 0, 2) == "*.") pattern = substr(pattern, 2);
    else if (substr(pattern, 0, 1) == ".") pattern = substr(pattern, 1);
    return target_domain == pattern;
}

function domain_matches_suffix(target_domain, suffix) {
    target_domain = lc(trim(as_string(target_domain)));
    suffix = lc(trim(as_string(suffix)));
    if (suffix == "") return false;
    if (substr(suffix, 0, 2) == "*.") suffix = substr(suffix, 2);
    else if (substr(suffix, 0, 1) == ".") suffix = substr(suffix, 1);

    if (target_domain == suffix) return true;
    let dot_suffix = "." + suffix;
    let s_len = length(dot_suffix);
    let t_len = length(target_domain);
    if (t_len < s_len) return false;
    return substr(target_domain, t_len - s_len) == dot_suffix;
}

function domain_matches_keyword(target_domain, keyword) {
    target_domain = lc(trim(as_string(target_domain)));
    keyword = lc(trim(as_string(keyword)));
    if (keyword == "") return false;
    return index(target_domain, keyword) >= 0;
}

function domain_matches_regex(target_domain, pattern) {
    target_domain = trim(as_string(target_domain));
    pattern = trim(as_string(pattern));
    if (pattern == "") return false;
    try {
        let r = match(target_domain, regexp(pattern));
        return r != null;
    } catch (e) {
        return false;
    }
}

function find_excluded_domain_match(section, target_domain) {
    let exc = connections.excluded_domain_conditions(section);
    for (let d in (exc.domain || [])) {
        if (domain_matches_exact(target_domain, d))
            return "full:" + d;
    }
    for (let s in (exc.domain_suffix || [])) {
        if (domain_matches_suffix(target_domain, s))
            return "domain:" + s;
    }
    for (let kw in (exc.domain_keyword || [])) {
        if (domain_matches_keyword(target_domain, kw))
            return "keyword:" + kw;
    }
    for (let rx in (exc.domain_regex || [])) {
        if (domain_matches_regex(target_domain, rx))
            return "regex:" + rx;
    }
    return null;
}

function is_boolean_flag_token(value) {
    let v = lc(trim(as_string(value)));
    return v == "" || v == "0" || v == "1" || v == "true" || v == "false" || v == "yes" || v == "no" || v == "on" || v == "off";
}

// ─── Community Services Catalog ───────────────────────────────────────────────

const KNOWN_COMMUNITY_DOMAINS = {
    telegram: [ "t.me", "telegram.org", "telegram.me", "telesco.pe", "tdesktop.com", "telegra.ph" ],
    discord: [ "discord.com", "discord.gg", "discordapp.com", "discordapp.net", "discordstatus.com", "watchanimeattheoffice.net", "discord-attachments-uploads-prd.storage.googleapis.com" ],
    meta: [ "facebook.com", "instagram.com", "whatsapp.com", "fbcdn.net", "cdninstagram.com", "meta.com", "threads.net", "messenger.com" ],
    twitter: [ "twitter.com", "x.com", "twimg.com", "t.co", "x.co" ],
    youtube: [ "youtube.com", "googlevideo.com", "ytimg.com", "youtu.be", "ggpht.com" ],
    roblox: [ "roblox.com", "rbxcdn.com", "robloxlabs.com" ],
    cloudflare: [ "cloudflare.com", "cloudflare-dns.com", "workers.dev" ],
    google_ai: [
        "gemini.google.com", "aistudio.google.com", "makersuite.google.com", "notebooklm.google.com",
        "bard.google.com", "deepmind.google", "generativelanguage.googleapis.com", "alkalimakersuite-pa.clients6.google.com"
    ],
    openai: [ "openai.com", "chatgpt.com", "oaistatic.com", "oaiusercontent.com", "sora.com" ],
    anthropic: [ "anthropic.com", "claude.ai", "claudeusercontent.com" ],
    xai: [ "x.ai", "grok.com" ],
    openrouter: [ "openrouter.ai", "poe.com", "groq.com", "mistral.ai", "together.ai", "fireworks.ai", "deepinfra.com", "cerebras.ai", "replicate.com", "fal.ai", "chutes.ai", "cohere.com", "lmarena.ai" ],
    cursor: [ "cursor.com", "cursor.sh", "cursorapi.com", "opencode.ai", "models.dev", "windsurf.com", "codeium.com", "grazie.ai", "jetbrains.ai", "trae.ai", "cline.bot", "roocode.com", "kilocode.ai", "lovable.dev", "bolt.new", "v0.dev", "devin.ai", "replit.com", "coderabbit.ai", "context7.com" ],
    perplexity: [ "perplexity.ai", "pplx.ai", "you.com", "genspark.ai", "consensus.app", "elicit.com", "scite.ai" ],
    copilot: [ "githubcopilot.com", "copilot-proxy.githubusercontent.com", "copilot.microsoft.com", "sydney.bing.com" ],
    deepseek: [ "deepseek.com", "chat.deepseek.com", "api.deepseek.com", "kimi.com", "kimi.ai", "moonshot.ai", "moonshot.cn", "qwen.ai", "chat.qwen.ai", "minimax.io", "z.ai", "manus.im", "dify.ai" ],
    midjourney: [ "midjourney.com", "civitai.com", "bfl.ai", "leonardo.ai", "ideogram.ai", "krea.ai", "recraft.ai", "magnific.ai", "stability.ai", "comfy.org", "openart.ai", "tripo3d.ai", "meshy.ai" ],
    elevenlabs: [ "elevenlabs.io", "suno.com", "udio.com", "runwayml.com", "klingai.com", "lumalabs.ai", "pika.art", "hailuoai.video", "heygen.com", "synthesia.io", "vidu.com", "pixverse.ai" ],
    huggingface: [ "huggingface.co", "hf.co", "ollama.com", "lmstudio.ai", "openwebui.com", "character.ai", "janitorai.com", "chub.ai", "novelai.net", "wandb.ai", "kaggle.com", "langchain.com" ],
    xbox: [ "xbox.com", "xboxlive.com", "xboxservices.com", "gamepass.com", "login.live.com", "account.microsoft.com", "xboxab.com", "bethesda.net", "forzamotorsport.net", "halowaypoint.com", "seaofthieves.com", "flightsimulator.com" ],
    playstation: [ "playstation.com", "playstation.net", "playstationnetwork.com", "sonyentertainmentnetwork.com", "ca.account.sony.com", "my.account.sony.com", "gaikai.com" ],
    nintendo: [ "nintendo.com", "nintendo.net", "nintendowifi.net", "nintendoswitch.com", "nintendoswitch2.com", "pokemon.com" ],
    consoles_all: [ "xbox.com", "xboxlive.com", "playstation.com", "playstation.net", "nintendo.com", "nintendo.net", "oculus.com", "picoxr.com" ],
    consoles_cdn: [ "assets1.xboxlive.com", "xvcf1.xboxlive.com", "dl.playstation.net", "ctest.cdn.nintendo.net", "d4c.nintendo.net", "steamos.cloud" ],
    handheld_consoles: [ "steamdeck.com", "steamos.cloud", "protondb.com", "decky.xyz", "retroarch.com", "emudeck.com", "batocera.org", "retroachievements.org", "anbernic.com" ],
    console_homebrew: [ "pretendo.network", "wiimmfi.de", "rc24.xyz", "insignia.live", "switchbrew.org", "hshop.erista.me", "tinfoil.io", "ps3xploit.me", "nopaystation.com" ],
    ubisoft: [ "ubisoft.com", "ubi.com", "uplay.com", "rainbowsix.com", "battleye.com" ],
    warthunder: [ "warthunder.com", "gaijin.net", "enlisted.net", "crossout.net" ],
    blizzard: [ "battle.net", "blizzard.com", "activision.com", "callofduty.com", "worldofwarcraft.com", "playoverwatch.com", "diablo4.com", "playhearthstone.com" ],
    gog: [ "gog.com", "gogalaxy.com", "gog-statics.com", "cdprojektred.com", "cyberpunk.net", "thewitcher.com" ],
    wargaming: [ "wargaming.net", "worldoftanks.eu", "worldofwarships.eu", "wotblitz.com" ],
    hoyoverse: [ "hoyoverse.com", "hoyolab.com", "genshinimpact.com", "kurogames.com", "wutheringwaves.kurogames.com" ],
    minecraft: [ "minecraft.net", "mojang.com", "minecraftservices.com", "curseforge.com", "modrinth.com", "nexusmods.com", "prismlauncher.org" ],
    rockstar: [ "rockstargames.com", "cfx.re", "fivem.net", "2k.com" ],
    pubg: [ "pubg.com", "krafton.com", "reachthefinals.com", "dayz.com", "vrchat.com", "deadbydaylight.com", "pathofexile.com", "warframe.com", "guildwars2.com", "albiononline.com", "easy.ac", "battleye.com" ],
    supercell: [ "supercell.com", "clashofclans.com", "clashroyale.com", "brawlstars.com" ],
    ads_hagezi_pro: [ "doubleclick.net", "googlesyndication.com", "googleadservices.com", "adservice.google.com", "an.yandex.ru", "mc.yandex.ru", "metrika.yandex.ru" ],
    xiaomi_smarttv_ads: [ "api.ad.xiaomi.com", "tracking.miui.com", "mistat.xiaomi.com", "sdkconfig.ad.xiaomi.com", "samsungads.com", "lgad.cjpowercast.com" ],
    meta_ads: [ "an.facebook.com", "pixel.facebook.com", "graph.instagram.com" ],
    netflix: [ "netflix.com", "nflxvideo.net", "nflximg.net", "nflxext.com" ],
    spotify: [ "spotify.com", "scdn.co", "spotifycdn.com" ],
    soundcloud_music: [ "soundcloud.com", "sndcdn.com", "deezer.com", "dzcdn.net", "tidal.com", "qobuz.com", "bandcamp.com", "genius.com", "last.fm", "mixcloud.com", "tunein.com", "discogs.com" ],
    rutracker_lampa: [ "rutracker.org", "rutor.info", "nnmclub.to", "kinozal.tv", "lostfilm.tv", "kinopub.me", "filmix.ac", "flibusta.is", "z-lib.gs", "annas-archive.org", "sci-hub.se" ],
    patreon_creators: [ "patreon.com", "medium.com", "substack.com", "deviantart.com", "artstation.com", "pixiv.net", "pximg.net", "gumroad.com", "ko-fi.com", "archiveofourown.org", "ficbook.net", "goodreads.com", "letterboxd.com" ],
    whatsapp: [ "whatsapp.com", "whatsapp.net", "wa.me" ],
    messengers: [ "signal.org", "whispersystems.org", "viber.com", "teamspeak.com", "myteamspeak.com", "guilded.gg", "matrix.org", "element.io", "threema.ch", "getsession.org", "simplex.chat", "wire.com" ],
    reddit: [ "reddit.com", "redd.it", "redditmedia.com", "redditstatic.com" ],
    zoom_teams: [ "zoom.us", "zoom.com", "meet.google.com", "teams.microsoft.com", "webex.com", "slack.com", "loom.com", "gather.town", "whereby.com", "jitsi.org" ],
    google_meet: [ "meet.google.com", "stun.l.google.com" ],
    linkedin: [ "linkedin.com", "licdn.com", "lnkd.in", "slideshare.net", "glassdoor.com", "indeed.com", "wellfound.com", "levels.fyi" ],
    tiktok: [ "tiktok.com", "tiktokv.com", "tiktokcdn.com", "musical.ly" ],
    twitch: [ "twitch.tv", "ttvnw.net", "jtvnw.net" ],
    steam: [ "steampowered.com", "steamcommunity.com", "steamstatic.com", "steamcontent.com" ],
    epicgames: [ "epicgames.com", "unrealengine.com", "fortnite.com" ],
    riot: [ "riotgames.com", "leagueoflegends.com", "playvalorant.com" ],
    origin: [ "ea.com", "origin.com" ],
    escapefromtarkov: [ "escapefromtarkov.com", "battlestategames.com" ],
    faceit: [ "faceit.com", "faceit-cdn.net" ],
    apple: [ "apple.com", "icloud.com", "mzstatic.com", "cdn-apple.com" ],
    microsoft: [ "microsoft.com", "live.com", "office.com", "windowsupdate.com", "azure.com" ],
    pinterest: [ "pinterest.com", "pinimg.com" ],
    torrent: [ "rutracker.org", "rutor.info", "nnmclub.to" ],
    docker: [ "docker.com", "docker.io" ],
    tor: [ "torproject.org" ],
    fastly: [ "fastly.net", "fastly.com" ],
    jetbrains: [ "jetbrains.com", "jetbrains.ai", "kotlinlang.org", "gradle.org", "maven.org", "android.com" ],
    gitlab_notion: [ "gitlab.com", "atlassian.com", "atlassian.net", "bitbucket.org", "trello.com", "notion.so", "miro.com", "linear.app", "asana.com", "clickup.com", "airtable.com", "postman.com", "sentry.io", "datadoghq.com", "grafana.com" ],
    figma_adobe: [ "figma.com", "canva.com", "adobe.com", "adobe.io", "behance.net", "framer.com", "webflow.com", "dribbble.com", "freepik.com", "flaticon.com", "envato.com", "shutterstock.com", "unsplash.com", "autodesk.com" ],
    pkg_registries: [ "hashicorp.com", "npmjs.org", "npmjs.com", "yarnpkg.com", "pnpm.io", "bun.sh", "deno.com", "jsdelivr.net", "pypi.org", "pythonhosted.org", "anaconda.org", "pytorch.org", "crates.io", "rust-lang.org", "golang.org", "pkg.go.dev", "nuget.org", "packagist.org", "brew.sh", "ghcr.io", "quay.io", "k8s.io", "archlinux.org", "alpinelinux.org", "debian.org", "ubuntu.com", "openwrt.org" ],
    speedtest: [ "speedtest.net", "ookla.com", "fast.com", "2ip.ru", "2ip.io", "whoer.net", "browserleaks.com", "ipleak.net", "ipinfo.io", "check-host.net", "ping.pe" ],
    crypto: [ "binance.com", "bybit.com", "okx.com", "bitget.com", "bingx.com", "kucoin.com", "gate.io", "htx.com", "mexc.com", "kraken.com", "coinbase.com", "uniswap.org", "jup.ag", "polymarket.com", "tradingview.com", "coinmarketcap.com", "coingecko.com", "defillama.com", "metamask.io", "phantom.app", "tonkeeper.com" ],
    paypal_fintech: [ "paypal.com", "wise.com", "revolut.com", "stripe.com", "payoneer.com", "skrill.com", "neteller.com", "n26.com", "monzo.com", "interactivebrokers.com", "investing.com", "bloomberg.com" ],
    belarus_inside: [ "zerkalo.io", "nashaniva.com", "charter97.org", "belsat.eu", "svaboda.org", "euroradio.fm", "devby.io", "citydog.io", "reform.news", "by.tribuna.com" ],
    steam_cdn: [ "steamcontent.com", "steampipe.akamaized.net", "dl.steam.ksyna.com", "steamserver.net" ],
    captive_ntp_stun: [ "captive.apple.com", "connectivitycheck.gstatic.com", "msftconnecttest.com", "pool.ntp.org", "time.cloudflare.com" ],
    ai_video: [ "klingai.com", "hailuoai.video", "lumalabs.ai", "pika.art", "heygen.com", "synthesia.io", "vidu.com", "pixverse.ai", "higgsfield.ai", "hedra.com", "topazlabs.com", "magnific.ai" ],
    ai_cloud_gpu: [ "runpod.io", "vast.ai", "replicate.com", "fal.ai", "fal.run", "together.ai", "fireworks.ai", "modal.com", "lambdalabs.com", "baseten.co", "deepinfra.com", "chutes.ai" ],
    youtube_images: [ "ytimg.com", "i.ytimg.com", "i9.ytimg.com", "ggpht.com", "yt3.ggpht.com", "yt4.ggpht.com" ],
    tmdb_metadata: [ "themoviedb.org", "image.tmdb.org", "api.themoviedb.org", "thetvdb.com", "imdb.com", "trakt.tv", "fanart.tv", "opensubtitles.org", "last.fm", "musicbrainz.org", "discogs.com" ],
    streaming_west: [ "disneyplus.com", "bamgrid.com", "max.com", "hbomax.com", "primevideo.com", "aiv-cdn.net", "hulu.com", "paramountplus.com", "peacocktv.com", "mubi.com", "plex.tv", "plex.direct" ],
    books_archives: [ "archive.org", "archive.is", "archive.ph", "ghostarchive.org", "annas-archive.org", "z-lib.gs", "singlelogin.re", "libgen.is", "sci-hub.se", "gutenberg.org", "researchgate.net", "academia.edu", "archiveofourown.org" ],
    podcasts_radio: [ "megaphone.fm", "art19.com", "simplecast.com", "acast.com", "omny.fm", "buzzsprout.com", "libsyn.com", "podbean.com", "pocketcasts.com", "overcast.fm", "audible.com", "storytel.com", "bookmate.com", "tunein.com", "di.fm", "radio.garden" ],
    discord_voice: [ "discord.media" ],
    callofduty: [ "demonware.net", "callofduty.com", "activision.com", "blzstatic.com" ],
    game_backends: [ "vivox.com", "unity3d.com", "photonengine.com", "exitgames.com", "playfabapi.com", "epicgames.dev" ],
    cs2_dota2: [ "steamdatagram.com", "valve.net", "counter-strike.net", "dota2.com" ],
    survival_coop: [ "bhvrdbd.com", "facepunch.com", "playrust.com", "huntshowdown.com", "crytek.com", "satisfactorygame.com", "deeprockgalactic.com", "seaofthieves.com" ],
    mmorpg: [ "pathofexile.com", "poecdn.com", "grindinggear.com", "guildwars2.com", "arena.net", "ncsoft.com", "finalfantasyxiv.com", "sqex.com", "elderscrollsonline.com", "albiononline.com", "playblackdesert.com", "eveonline.com", "robertsspaceindustries.com", "runescape.com" ],
    netease_tencent_games: [ "marvelrivals.com", "playdeltaforce.com", "oncehuman.game", "arenabreakoutinfinite.com", "narakathegame.com", "fragpunk.com", "pubgmobile.com", "nikke-en.com", "strinova.com", "netease.com", "easebar.com", "loadingbay.com", "intlgame.com", "proximabeta.com" ],
    japanese_publishers: [ "fromsoftware-game.jp", "bandainamcoent.com", "capcom.com", "sega.com", "square-enix.com", "konami.net", "konami.com" ],
    fighting_racing: [ "wbgames.com", "wbplay.com", "agoragames.com", "buckler.capcom.com", "iracing.com", "lowfuelmotorsport.com", "raceroom.com", "fanatec.com", "mozaracing.com", "simagic.com" ],
    strategy_sim: [ "paradoxinteractive.com", "paradoxplaza.com", "ageofempires.com", "totalwar.com", "truckersmp.com", "flightsimulator.com", "x-plane.com", "navigraph.com", "vatsim.net" ],
    meta_quest: [ "oculus.com", "oculuscdn.com", "meta.com", "picoxr.com", "vive.com", "viveport.com", "pimax.com", "sidequestvr.com", "vrdesktop.net" ],
    chess_boardgames: [ "chess.com", "chesscomfiles.com", "lichess.org", "geoguessr.com", "dndbeyond.com", "wizards.com", "roll20.net", "foundryvtt.com", "boardgamearena.com", "tabletopia.com" ],
    gaming_mods_stats: [ "thunderstore.io", "gcdn.thunderstore.io", "overwolf.com", "wemod.com", "moddb.com", "gamebanana.com", "steamdb.info", "tracker.gg", "op.gg", "u.gg", "mobalytics.gg", "dotabuff.com", "opendota.com", "stratz.com", "leetify.com", "maxroll.gg", "wowhead.com", "poe.ninja", "hltv.org" ],
    google_services: [ "google.com", "gmail.com", "drive.google.com", "docs.google.com", "maps.google.com", "translate.google.com", "gstatic.com", "googleapis.com", "googleusercontent.com" ],
    captcha_auth: [ "challenges.cloudflare.com", "hcaptcha.com", "recaptcha.net", "arkoselabs.com", "funcaptcha.com", "geetest.com", "datadome.co", "auth0.com", "okta.com", "clerk.com" ],
    cloud_gaming_remote: [ "geforcenow.com", "nvidiagrid.net", "boosteroid.com", "parsec.app", "shadow.tech", "teamviewer.com", "anydesk.com", "rustdesk.com", "nomachine.com", "tailscale.com", "zerotier.com" ],
    cloud_storage: [ "mega.nz", "mega.co.nz", "mega.io", "dropbox.com", "wetransfer.com", "we.tl", "pixeldrain.com", "gofile.io", "catbox.moe", "mediafire.com", "box.com", "pcloud.com", "sync.com", "terabox.com" ],
    gamedev_3d: [ "unity.com", "unity3d.com", "autodesk.com", "chaos.com", "maxon.net", "blender.org", "godotengine.org", "sidefx.com", "quixel.com", "fab.com", "sketchfab.com", "artstation.com", "polyhaven.com", "printables.com" ],
    security_passwords: [ "bitwarden.com", "bitwarden.eu", "1password.com", "nordpass.com", "dashlane.com", "keepersecurity.com", "enpass.io", "proton.me", "protonmail.com", "tuta.com", "virustotal.com", "malwarebytes.com", "avast.com", "avg.com", "eset.com", "bitdefender.com", "norton.com", "avira.com" ],
    smarthome_iot: [ "bambulab.com", "bblmw.com", "makerworld.com", "crealitycloud.com", "prusa3d.com", "home-assistant.io", "nabu.casa", "esphome.io", "zigbee2mqtt.io", "tuya.com", "ewelink.cc", "aqara.com", "roborock.com", "dreametech.com", "meethue.com" ],
    smarttv_apps: [ "samsungcloudsolution.com", "samsungotn.net", "samsungqbe.com", "samsungosp.com", "lgappstv.com", "lgtvsdp.com", "lgtvcommon.com" ],
    tv_boxes: [ "tv.apple.com", "atv-ext.apple.com", "chromecast.com", "shield.nvidia.com", "roku.com", "plex.tv", "kodi.tv", "dune-hd.com", "zidoo.tv" ],
    smart_cars: [ "lixiang.com", "chj.com", "zeekrlife.com", "zeekr.com", "byd.com", "voyah.com.cn", "geely.com", "changan.com.cn", "xiaomiev.com", "nio.com", "xpeng.com", "tesla.com", "bmw.com", "mercedes-benz.com" ],
    linux_repos: [ "flathub.org", "snapcraft.io", "launchpad.net", "archlinux.org", "proxmox.com", "redhat.com", "fedoraproject.org", "debian.org", "alpinelinux.org", "kali.org", "nixos.org" ],
    doh_dot_dns: [ "cloudflare-dns.com", "dns.google", "dns.quad9.net", "dns.adguard-dns.com", "dns.nextdns.io", "doh.opendns.com", "freedns.controld.com", "dns.mullvad.net" ],
    travel_booking: [ "booking.com", "bstatic.com", "airbnb.com", "muscache.com", "agoda.com", "hostelworld.com", "expedia.com", "hotels.com", "trip.com", "skyscanner.net", "kayak.com", "momondo.com", "tripadvisor.com", "flightradar24.com", "marinetraffic.com" ],
    shopping_global: [ "iherb.com", "amazon.com", "ebay.com", "dewu.com", "poizon.com", "stockx.com", "goat.com", "chrono24.com", "farfetch.com", "asos.com", "yoox.com", "net-a-porter.com", "nike.com", "adidas.com", "uniqlo.com", "zara.com", "ikea.com" ],
    edtech_learning: [ "coursera.org", "udemy.com", "edx.org", "udacity.com", "khanacademy.org", "quizlet.com", "duolingo.com", "babbel.com", "busuu.com", "ankiweb.net", "leetcode.com", "kaggle.com", "hackerrank.com", "codewars.com", "freecodecamp.org" ],
    freelance_remote: [ "upwork.com", "fiverr.com", "freelancer.com", "toptal.com", "peopleperhour.com", "guru.com", "99designs.com", "behance.net", "dribbble.com", "deel.com", "remote.com", "oysterhr.com", "payoneer.com" ],
    sports_fitness: [ "strava.com", "garmin.com", "connect.garmin.com", "zwift.com", "komoot.com", "wahoofitness.com", "whoop.com", "myfitnesspal.com", "flashscore.com", "sofascore.com", "transfermarkt.com", "f1tv.formula1.com", "ufcfightpass.com", "nba.com", "nhl.com" ],
    android_ads_block: [ "googleadservices.com", "googlesyndication.com", "applovin.com", "unityads.unity3d.com", "ironsrc.com", "vungle.com", "mintegral.com", "chartboost.com", "inmobi.com", "adcolony.com", "tapjoy.com", "an.yandex.ru", "ads.vk.com" ],
    gambling_block: [ "1xbet.com", "melbet.com", "mostbet.com", "pin-up.casino", "stake.com", "1win.pro" ],
    phishing_malware_block: [ "doubleclick.net" ],
    telemetry_mobile_block: [ "appsflyer.com", "adjust.com", "branch.io", "kochava.com", "singular.net", "applovin.com", "unityads.unity3d.com", "ironsrc.com", "vungle.com", "mintegral.com" ],
    games_all: [
        "steampowered.com", "steamcommunity.com", "steamstatic.com", "steamcontent.com",
        "epicgames.com", "unrealengine.com", "fortnite.com",
        "ubisoft.com", "ubi.com", "uplay.com", "rainbowsix.com",
        "warthunder.com", "gaijin.net", "enlisted.net", "crossout.net",
        "battle.net", "blizzard.com", "activision.com", "callofduty.com", "worldofwarcraft.com", "playoverwatch.com", "diablo4.com",
        "riotgames.com", "leagueoflegends.com", "playvalorant.com",
        "ea.com", "origin.com",
        "xbox.com", "xboxlive.com", "xboxservices.com", "gamepass.com", "bethesda.net",
        "playstation.com", "playstation.net", "playstationnetwork.com", "sonyentertainmentnetwork.com",
        "nintendo.com", "nintendo.net", "nintendowifi.net", "pokemon.com",
        "gog.com", "gogalaxy.com", "cdprojektred.com", "cyberpunk.net", "thewitcher.com",
        "wargaming.net", "worldoftanks.eu", "worldofwarships.eu", "wotblitz.com",
        "hoyoverse.com", "hoyolab.com", "genshinimpact.com", "kurogames.com",
        "minecraft.net", "mojang.com", "minecraftservices.com", "curseforge.com", "modrinth.com", "nexusmods.com",
        "rockstargames.com", "cfx.re", "fivem.net", "2k.com",
        "roblox.com", "rbxcdn.com", "robloxlabs.com",
        "supercell.com", "clashofclans.com", "clashroyale.com", "brawlstars.com",
        "escapefromtarkov.com", "battlestategames.com",
        "faceit.com", "faceit-cdn.net",
        "pubg.com", "krafton.com", "reachthefinals.com", "dayz.com", "vrchat.com", "deadbydaylight.com", "pathofexile.com", "warframe.com", "battleye.com", "easy.ac"
    ],
    ai_all: [
        "openai.com", "chatgpt.com", "oaistatic.com", "oaiusercontent.com", "sora.com",
        "claude.ai", "anthropic.com", "claudeusercontent.com",
        "gemini.google.com", "aistudio.google.com", "makersuite.google.com", "notebooklm.google.com",
        "notebooklm.google", "bard.google.com", "deepmind.google", "jules.google.com", "idx.google.com",
        "labs.google", "generativelanguage.googleapis.com", "proactivebackend-pa.googleapis.com",
        "alkalimakersuite-pa.clients6.google.com", "alkalisuite-pa.clients6.google.com",
        "x.ai", "grok.com",
        "openrouter.ai", "poe.com", "groq.com", "mistral.ai", "together.ai", "fireworks.ai", "deepinfra.com", "cerebras.ai", "replicate.com", "fal.ai", "chutes.ai", "cohere.com", "lmarena.ai",
        "cursor.com", "cursor.sh", "cursorapi.com", "opencode.ai", "models.dev", "windsurf.com", "codeium.com", "grazie.ai", "jetbrains.ai", "trae.ai", "cline.bot", "roocode.com", "kilocode.ai", "lovable.dev", "bolt.new", "v0.dev", "devin.ai", "replit.com", "coderabbit.ai", "context7.com",
        "perplexity.ai", "pplx.ai", "you.com", "genspark.ai", "consensus.app", "elicit.com", "scite.ai",
        "githubcopilot.com", "copilot-proxy.githubusercontent.com", "copilot.microsoft.com", "sydney.bing.com",
        "deepseek.com", "chat.deepseek.com", "api.deepseek.com", "kimi.com", "kimi.ai", "moonshot.ai", "moonshot.cn", "qwen.ai", "chat.qwen.ai", "minimax.io", "z.ai", "manus.im", "dify.ai",
        "midjourney.com", "civitai.com", "bfl.ai", "leonardo.ai", "ideogram.ai", "krea.ai", "recraft.ai", "magnific.ai", "stability.ai", "comfy.org", "openart.ai", "tripo3d.ai", "meshy.ai",
        "elevenlabs.io", "suno.com", "udio.com", "runwayml.com", "klingai.com", "lumalabs.ai", "pika.art", "hailuoai.video", "heygen.com", "synthesia.io", "vidu.com", "pixverse.ai",
        "huggingface.co", "hf.co", "ollama.com", "lmstudio.ai", "openwebui.com", "character.ai", "janitorai.com", "chub.ai", "novelai.net", "wandb.ai", "kaggle.com", "langchain.com"
    ],
    ru_whitelist: [ "gosuslugi.ru", "yandex.ru", "vk.com", "sberbank.ru", "tbank.ru", "ozon.ru", "wildberries.ru" ],
    ru_domains: [ "yandex.ru", "vk.com", "mail.ru", "gosuslugi.ru", "sberbank.ru", "ozon.ru", "wildberries.ru" ],
    ru_only_inside: [ "gosuslugi.ru", "nalog.ru", "mos.ru", "rzd.ru", "sberbank.ru" ],
    push: [ "push.apple.com", "mtalk.google.com", "fcm.googleapis.com" ],
    roscomvpn_whitelist: [ "gosuslugi.ru", "yandex.ru", "vk.com", "sberbank.ru", "tbank.ru", "ozon.ru", "wildberries.ru" ],
    roscomvpn_ru: [ "yandex.ru", "vk.com", "mail.ru", "gosuslugi.ru", "sberbank.ru", "ozon.ru", "wildberries.ru" ],
    ru_available_only_inside: [ "gosuslugi.ru", "nalog.ru", "mos.ru", "rzd.ru", "sberbank.ru" ],
    geosite_ru: [
        "yandex.ru", "vk.com", "mail.ru", "gosuslugi.ru", "sberbank.ru", "rambler.ru",
        "dzen.ru", "rutube.ru", "ozon.ru", "wildberries.ru", "avito.ru", "kinopoisk.ru",
        "rbc.ru", "tinkoff.ru", "t-bank.ru", "mos.ru", "ya.ru", "2ch.hk", "pikabu.ru"
    ],
    russia_inside: [
        "youtube.com", "instagram.com", "facebook.com", "twitter.com", "x.com",
        "discord.com", "gemini.google.com", "chatgpt.com", "openai.com", "rutracker.org"
    ],
    russia_outside: [
        "yandex.ru", "vk.com", "mail.ru", "gosuslugi.ru", "sberbank.ru", "rambler.ru",
        "dzen.ru", "rutube.ru", "ozon.ru", "wildberries.ru", "avito.ru", "kinopoisk.ru",
        "rbc.ru", "tinkoff.ru", "t-bank.ru", "mos.ru", "ya.ru"
    ],
    ukraine_inside: [
        "vk.com", "ok.ru", "mail.ru", "yandex.ru", "ya.ru", "kaspersky.ru",
        "1c.ru", "rutube.ru", "dzen.ru"
    ]
};

const KNOWN_COMMUNITY_SUBNETS = {
    telegram: [
        "5.28.192.0/18", "91.105.192.0/23", "91.108.4.0/22", "91.108.8.0/21",
        "91.108.16.0/21", "91.108.56.0/22", "95.161.64.0/20", "149.154.160.0/20",
        "185.76.151.0/24", "194.221.0.0/16"
    ],
    discord: [
        "162.158.0.0/15"
    ],
    meta: [
        "157.240.0.0/16", "31.13.64.0/18", "129.134.0.0/16", "185.60.216.0/22"
    ],
    cloudflare: [
        "173.245.48.0/20", "103.21.244.0/22", "103.22.200.0/22", "103.31.4.0/22",
        "141.101.64.0/18", "108.162.192.0/18", "190.93.240.0/20", "188.114.96.0/20",
        "197.234.240.0/22", "198.41.128.0/17", "162.158.0.0/15", "104.16.0.0/13",
        "104.24.0.0/14", "172.64.0.0/13", "131.0.72.0/22"
    ],
    et_spamhaus_block: [ "1.10.16.0/20", "1.19.0.0/16", "1.32.128.0/18" ],
    hagezi_tif_ip_block: [ "1.0.218.230/32", "1.2.185.92/32", "1.12.55.80/32" ],
    botnet_attackers_ip_block: [ "1.12.55.80/32", "1.12.70.212/32", "1.12.229.231/32" ]
};

function canonical_community_subnet_name(community_name) {
    let rule_cfg = require("config.rule");
    if (type(rule_cfg.canonical_community_subnet_service) == "function")
        return rule_cfg.canonical_community_subnet_service(community_name);
    return as_string(community_name);
}

function find_local_community_ruleset_file(community_name) {
    let canonical = canonical_community_subnet_name(community_name);
    let names = (canonical != "" && canonical != community_name) ? [ community_name, canonical ] : [ community_name ];
    let folders = [];
    for (let env_dir in [ getenv("TMP_RULESET_FOLDER"), getenv("TACHYON_RULESETS_DIR"), "/tmp/tachyon-core/rulesets", "/etc/tachyon/rulesets", "/usr/share/tachyon/rulesets" ]) {
        if (env_dir != null && trim(env_dir) != "" && index(folders, env_dir) < 0)
            push(folders, env_dir);
    }
    let candidates = [];
    for (let dir in folders) {
        for (let name in names) {
            push(candidates, dir + "/community-" + name + ".trs");
            push(candidates, dir + "/community-" + name + ".srs");
        }
    }
    for (let p in candidates) {
        let st = fs.stat(p);
        if (st != null && st.type == "file" && (st.size || 0) > 0)
            return p;
    }
    return null;
}

function run_binary_ruleset_match_file(rs_path, target_value, is_ip) {
    if (getenv("TACHYON_PACKAGE_TEST_MODE") != null || getenv("TACHYON_UCI_STATE_FILE") != null)
        return false;
    if (rs_path == null || rs_path == "")
        return false;
    let st = fs.stat(rs_path);
    if (st == null || st.type != "file" || (st.size || 0) <= 0)
        return false;
    let bins = [ "/usr/bin/tachyon-core", "/usr/sbin/tachyon-core" ];
    let flag = is_ip ? "--ip" : "--domain";
    for (let bin in bins) {
        if (fs.stat(bin) == null)
            continue;
        let out = exec.command_output_from_args([ bin, "rule-set", "match", rs_path, flag, target_value ]);
        if (out == null || out == "")
            out = exec.command_output_from_args([ bin, "rule-set", "match", rs_path, target_value ]);
        if (out != null && out != "" && (match(out, /\[[0-9]+\][ \t]*match/) != null || (index(out, "match") >= 0 && index(out, "no match") < 0)))
            return true;
    }
    return false;
}

function check_binary_ruleset_match(community_name, target_value) {
    let rs_path = find_local_community_ruleset_file(community_name);
    if (rs_path == null)
        return false;
    let is_ip = match(as_string(target_value), /^[0-9.]+$/) != null || index(as_string(target_value), ":") >= 0;
    return run_binary_ruleset_match_file(rs_path, target_value, is_ip);
}

let _json_ruleset_cache = {};

function load_cached_json_ruleset(path) {
    path = as_string(path);
    if (path == "")
        return null;
    if (exists(_json_ruleset_cache, path))
        return _json_ruleset_cache[path];
    let parsed = common.read_json_file(path);
    _json_ruleset_cache[path] = (type(parsed) == "object" && type(parsed.rules) == "array") ? parsed : null;
    return _json_ruleset_cache[path];
}

function match_domain_in_json_ruleset(target_domain, path) {
    let rs = load_cached_json_ruleset(path);
    if (rs == null)
        return null;
    for (let rule in rs.rules) {
        if (type(rule) != "object")
            continue;
        if (type(rule.domain) == "array") {
            for (let d in rule.domain) {
                if (domain_matches_exact(target_domain, d))
                    return "domain:" + d;
            }
        }
        if (type(rule.domain_suffix) == "array") {
            for (let ds in rule.domain_suffix) {
                if (domain_matches_suffix(target_domain, ds))
                    return "domain_suffix:" + ds;
            }
        }
        if (type(rule.domain_keyword) == "array") {
            for (let dk in rule.domain_keyword) {
                if (domain_matches_keyword(target_domain, dk))
                    return "domain_keyword:" + dk;
            }
        }
        if (type(rule.domain_regex) == "array") {
            for (let dr in rule.domain_regex) {
                if (domain_matches_regex(target_domain, dr))
                    return "domain_regex:" + dr;
            }
        }
    }
    return null;
}

function match_ip_in_json_ruleset(target_ip, path) {
    let rs = load_cached_json_ruleset(path);
    if (rs == null)
        return null;
    for (let rule in rs.rules) {
        if (type(rule) != "object" || type(rule.ip_cidr) != "array")
            continue;
        for (let cidr in rule.ip_cidr) {
            if (ipv4_in_cidr(target_ip, cidr))
                return cidr;
        }
    }
    return null;
}

function match_plain_list_file(target_value, path, is_ip) {
    let data = fs.readfile(path);
    if (data == null)
        return null;
    for (let line in split(as_string(data), "\n")) {
        let hash_pos = index(line, "#");
        if (hash_pos >= 0)
            line = substr(line, 0, hash_pos);
        line = trim(replace(line, "\r", ""));
        if (line == "")
            continue;
        if (is_ip) {
            if (ipv4_in_cidr(target_value, line))
                return line;
        } else {
            if (substr(line, 0, 5) == "full:") {
                if (domain_matches_exact(target_value, substr(line, 5)))
                    return line;
            } else if (substr(line, 0, 7) == "domain:") {
                if (domain_matches_suffix(target_value, substr(line, 7)))
                    return line;
            } else if (substr(line, 0, 8) == "keyword:") {
                if (domain_matches_keyword(target_value, substr(line, 8)))
                    return line;
            } else if (substr(line, 0, 6) == "regex:") {
                if (domain_matches_regex(target_value, substr(line, 6)))
                    return line;
            } else if (domain_matches_suffix(target_value, line)) {
                return line;
            }
        }
    }
    return null;
}

function check_custom_reference_match(target_value, reference, is_ip) {
    reference = trim(as_string(reference));
    if (reference == "")
        return false;
    let folders = [
        getenv("TMP_RULESET_FOLDER") || "/tmp/tachyon-core/rulesets",
        "/etc/tachyon/rulesets",
        "/usr/share/tachyon/rulesets"
    ];
    let tag_name = "inline-custom-" + get_runtime_rulesets().hash12(reference) + "-ruleset";
    for (let folder in folders) {
        let json_path = folder + "/" + tag_name + ".json";
        if (is_ip) {
            if (match_ip_in_json_ruleset(target_value, json_path) != null)
                return true;
        } else {
            if (match_domain_in_json_ruleset(target_value, json_path) != null)
                return true;
        }
        let srs_path = folder + "/" + tag_name + ".srs";
        if (run_binary_ruleset_match_file(srs_path, target_value, is_ip))
            return true;
    }
    if (substr(reference, 0, 1) == "/") {
        let ext = get_runtime_rulesets().file_extension(reference);
        if (ext == "json") {
            return is_ip
                ? (match_ip_in_json_ruleset(target_value, reference) != null)
                : (match_domain_in_json_ruleset(target_value, reference) != null);
        }
        if (ext == "srs" || ext == "trs")
            return run_binary_ruleset_match_file(reference, target_value, is_ip);
        if (match_plain_list_file(target_value, reference, is_ip) != null)
            return true;
    }
    return false;
}

function check_section_compiled_lists_match(section_name, target_value, is_ip) {
    section_name = trim(as_string(section_name));
    if (section_name == "")
        return null;
    let folders = [
        getenv("TMP_RULESET_FOLDER") || "/tmp/tachyon-core/rulesets",
        "/etc/tachyon/rulesets",
        "/usr/share/tachyon/rulesets"
    ];
    let suffixes = is_ip
        ? [ "-lists-ruleset.json", "-lists-ruleset-subnets.json", "-remote-subnet-ruleset.json" ]
        : [ "-lists-ruleset.json", "-lists-ruleset-domains.json", "-remote-domain-ruleset.json" ];
    for (let folder in folders) {
        for (let sfx in suffixes) {
            let path = folder + "/" + section_name + sfx;
            let hit = is_ip
                ? match_ip_in_json_ruleset(target_value, path)
                : match_domain_in_json_ruleset(target_value, path);
            if (hit != null)
                return hit;
        }
    }
    return null;
}

function check_community_domain_match(target_domain, community_name) {
    community_name = lc(trim(as_string(community_name)));
    let domains = KNOWN_COMMUNITY_DOMAINS[community_name];
    if (type(domains) == "array") {
        for (let d in domains) {
            if (domain_matches_suffix(target_domain, d)) {
                return true;
            }
        }
    }
    if (check_binary_ruleset_match(community_name, target_domain))
        return true;
    // Also check direct substring of service name
    if (index(target_domain, community_name) >= 0) {
        return true;
    }
    return false;
}

function check_community_ip_match(target_ip, community_name) {
    community_name = lc(trim(as_string(community_name)));
    let canonical = canonical_community_subnet_name(community_name);
    let subnets = KNOWN_COMMUNITY_SUBNETS[community_name] || KNOWN_COMMUNITY_SUBNETS[canonical];
    let target_is_v6 = index(target_ip, ":") >= 0;
    if (type(subnets) == "array") {
        for (let cidr in subnets) {
            let cidr_is_v6 = index(cidr, ":") >= 0;
            if (target_is_v6 == cidr_is_v6 && (target_is_v6 ? ipv6_in_cidr(target_ip, cidr) : ipv4_in_cidr(target_ip, cidr))) {
                return true;
            }
        }
    }
    // Also check local compiled ruleset list file if exists
    let names = (canonical != "" && canonical != community_name) ? [ community_name, canonical ] : [ community_name ];
    let folders = [];
    for (let env_dir in [ getenv("TMP_RULESET_FOLDER"), getenv("TACHYON_RULESETS_DIR"), "/tmp/tachyon-core/rulesets", "/etc/tachyon/rulesets", "/usr/share/tachyon/rulesets" ]) {
        if (env_dir != null && trim(env_dir) != "" && index(folders, env_dir) < 0)
            push(folders, env_dir);
    }
    let lst_candidates = [];
    for (let dir in folders) {
        for (let name in names)
            push(lst_candidates, dir + "/community-subnets-" + name + ".lst");
    }
    for (let subnets_file in lst_candidates) {
        let data = fs.readfile(subnets_file);
        if (data != null) {
            for (let line in split(as_string(data), "\n")) {
                line = trim(line);
                if (line != "" && index(line, "#") < 0) {
                    let cidr_is_v6 = index(line, ":") >= 0;
                    if (target_is_v6 == cidr_is_v6 && (target_is_v6 ? ipv6_in_cidr(target_ip, line) : ipv4_in_cidr(target_ip, line))) {
                        return true;
                    }
                }
            }
        }
    }
    if (check_binary_ruleset_match(community_name, target_ip))
        return true;
    return false;
}

function target_matches_country(target_info, cc, is_domain, is_ip) {
    cc = lc(trim(as_string(cc)));
    if (cc == "") return false;
    if (cc == "non-ru") cc = "ru";

    if (is_domain) {
        if (domain_matches_suffix(target_info.host, cc)) return true;
        if (cc == "ru" && (domain_matches_suffix(target_info.host, "su") || domain_matches_suffix(target_info.host, "xn--p1ai") || domain_matches_suffix(target_info.host, "рф"))) return true;
        if (check_community_domain_match(target_info.host, "geosite_" + cc)) return true;
        if (cc == "ru" && check_community_domain_match(target_info.host, "ru_domains")) return true;
    }
    if (is_ip) {
        if (check_community_ip_match(target_info.host, "geoip_" + cc)) return true;
    }
    return false;
}

// ─── Client / Device Classification ──────────────────────────────────────────

function classify_client(client_in, uci_cfg) {
    let raw = trim(as_string(client_in));
    let settings = uci_cfg.settings || {};
    let excluded_raw = settings.excluded_clients || settings.excluded_ips || [];
    let excluded_list = [];
    if (type(excluded_raw) == "string") {
        for (let w in split(excluded_raw, /[ \t,]+/)) {
            if (w != "") push(excluded_list, lc(trim(w)));
        }
    } else if (type(excluded_raw) == "array") {
        for (let item in excluded_raw) {
            let str = lc(trim(as_string(item)));
            if (str != "") push(excluded_list, str);
        }
    }

    let is_mac = core_ip.valid_mac(raw);
    let is_ip = core_ip.valid_ip(raw);
    let resolved_ips = [];
    let client_mac = is_mac ? lc(raw) : null;
    let client_ip = is_ip ? raw : null;

    if (is_mac) {
        resolved_ips = core_ip.resolve_mac_to_ips(client_mac);
        if (length(resolved_ips) > 0) {
            client_ip = resolved_ips[0];
        }
    }

    // Check if client is router itself
    let is_router = (raw == "127.0.0.1" || raw == "::1" || raw == "router" || raw == "local");

    // Check if client is in exclusion list
    let is_excluded = false;
    let exclusion_match = null;
    for (let exc in excluded_list) {
        if (client_ip != null && (exc == lc(client_ip) || ipv4_in_cidr(client_ip, exc))) {
            is_excluded = true;
            exclusion_match = exc;
            break;
        }
        if (client_mac != null && exc == client_mac) {
            is_excluded = true;
            exclusion_match = exc;
            break;
        }
        for (let res_ip in resolved_ips) {
            if (exc == lc(res_ip) || ipv4_in_cidr(res_ip, exc)) {
                is_excluded = true;
                exclusion_match = exc;
                break;
            }
        }
        if (is_excluded) break;
    }

    let client_type = "lan_client";
    if (is_router) client_type = "router_local";
    else if (is_excluded) client_type = "excluded";
    else if (raw == "") client_type = "default_lan";

    return {
        raw: raw,
        ip: client_ip || (is_router ? "127.0.0.1" : (raw != "" && is_ip ? raw : "192.168.1.100")),
        mac: client_mac,
        resolved_ips: resolved_ips,
        type: client_type,
        is_router: is_router,
        is_excluded: is_excluded,
        exclusion_match: exclusion_match
    };
}

// ─── UCI Configuration Loader ────────────────────────────────────────────────

function load_uci_tachyon_config() {
    let result = {
        settings: {},
        sections: [],
        conditions: {},
        outbound_sources: {},
        outbound_groups: {},
        balancers: {},
        nodes: [],
        dns_hosts: []
    };
    let c = uci_core.cursor();
    if (!c) return result;
    if (!uci_core.load(CONFIG_NAME))
        return result;
    try {
        connections.set_item_sections_from_cursor(c, CONFIG_NAME);
    } catch (e) {
        return result;
    }

    let raw_settings = c.get_all(CONFIG_NAME, "settings");
    if (type(raw_settings) == "object") {
        result.settings = raw_settings;
    }

    c.foreach(CONFIG_NAME, "section", function(s) {
        push(result.sections, s);
    });

    c.foreach(CONFIG_NAME, "condition", function(s) {
        if (s[".name"])
            result.conditions[s[".name"]] = s;
    });

    c.foreach(CONFIG_NAME, "outbound_source", function(s) {
        if (s[".name"])
            result.outbound_sources[s[".name"]] = s;
    });

    c.foreach(CONFIG_NAME, "outbound_group", function(s) {
        if (s[".name"])
            result.outbound_groups[s[".name"]] = s;
    });

    c.foreach(CONFIG_NAME, "balancer", function(s) {
        if (s[".name"])
            result.balancers[s[".name"]] = s;
    });

    c.foreach(CONFIG_NAME, "node", function(s) {
        push(result.nodes, s);
    });
    c.foreach(CONFIG_NAME, "outbound_server", function(s) {
        push(result.nodes, s);
    });

    c.foreach(CONFIG_NAME, "dns_host", function(s) {
        push(result.dns_hosts, s);
    });

    return result;
}

// ─── Section Matching Engine ─────────────────────────────────────────────────

function parse_items_list(val) {
    if (val == null) return [];
    let lines = type(val) == "array" ? val : split(as_string(val), /[\r\n]+/);
    let res = [];
    for (let raw_line in lines) {
        let line = replace(as_string(raw_line), /(^|[ \t]+)\/\/.*$/, "");
        line = replace(line, /(^|[ \t]+)#.*$/, "");
        line = trim(line);
        if (line == "")
            continue;
        for (let part in split(line, /[ \t,]+/)) {
            part = trim(part);
            if (part != "") push(res, part);
        }
    }
    return res;
}

function effective_section_for_match(section) {
    if (type(section) != "object")
        return {};
    let cond_refs = parse_items_list(section.condition_refs);
    if (length(cond_refs) == 0)
        return section;
    let merged = {};
    for (let k, v in section)
        merged[k] = v;

    let list_keys = [
        "community_lists", "community", "community_subnets", "rule_set",
        "rule_set_with_subnets", "domain_ip_lists", "domain_lists", "custom_domain_lists",
        "domain", "domain_suffix", "domain_keyword", "domain_regex", "user_domains",
        "excluded_domains", "excluded_domains_text",
        "ip_cidr", "ip", "subnets", "ports", "port", "protocol", "excluded_protocol",
        "source_ip_cidr", "fully_routed_ips", "excluded_ips",
        "device_ip", "devices", "device_mac", "source_macs", "dscp", "source_inbounds",
        "geoip_country"
    ];

    let c = uci_core.cursor();
    uci_core.load(CONFIG_NAME);

    for (let cid in cond_refs) {
        let cond = c ? c.get_all(CONFIG_NAME, cid) : null;
        if (type(cond) != "object" || cond.enabled == "0")
            continue;
        for (let lk in list_keys) {
            let add_items = parse_items_list(cond[lk]);
            if (length(add_items) > 0) {
                let cur = parse_items_list(merged[lk]);
                for (let it in add_items) {
                    if (index(cur, it) < 0)
                        push(cur, it);
                }
                merged[lk] = cur;
            }
        }
        if (cond.geoip_mode && !merged.geoip_mode)
            merged.geoip_mode = cond.geoip_mode;
        if (cond.match_all == "1")
            merged.match_all = "1";
    }
    return merged;
}

function parse_combined_items(section, keys) {
    let out = [];
    for (let k in keys) {
        for (let it in parse_items_list(section[k])) {
            if (index(out, it) < 0)
                push(out, it);
        }
    }
    return out;
}

function resolve_effective_section_action(section, uci_cfg) {
    if (type(section) != "object")
        return "direct";
    let act = lc(trim(as_string(section.action || "outbound")));
    if (act != "connection")
        return act;
    let bal_refs = parse_items_list(section.balancer_refs);
    let src_refs = parse_items_list(section.outbound_source_refs);
    let sources_map = (uci_cfg && type(uci_cfg.outbound_sources) == "object") ? uci_cfg.outbound_sources : {};
    if (length(bal_refs) == 0 && length(src_refs) > 0) {
        let first_dpi = "";
        let has_proxy_src = false;
        for (let sid in src_refs) {
            let src = sources_map[sid];
            if (type(src) != "object" || src.enabled == "0")
                continue;
            let st = lc(trim(as_string(src.source_type || "subscription")));
            if (st == "desync") {
                if (first_dpi == "")
                    first_dpi = st;
            } else {
                has_proxy_src = true;
            }
        }
        if (first_dpi != "" && !has_proxy_src)
            return first_dpi;
    }
    return act;
}

function evaluate_atomic_clause_match_inner(section, client_info, target_info, port, proto) {
    if (type(section) != "object" || section.enabled == "0")
        return null;

    let client_Matches_Entry = function(entry) {
        entry = lc(trim(as_string(entry)));
        if (entry == "")
            return false;
        if (client_info.ip != null && (entry == lc(client_info.ip) || ipv4_in_cidr(client_info.ip, entry)))
            return true;
        if (client_info.mac != null && replace(entry, "-", ":") == replace(client_info.mac, "-", ":"))
            return true;
        if (core_ip.valid_mac(entry) && client_info.ip != null) {
            for (let res_ip in core_ip.resolve_mac_to_ips(entry)) {
                if (lc(res_ip) == lc(client_info.ip) || ipv4_in_cidr(client_info.ip, res_ip))
                    return true;
            }
        }
        return false;
    };

    // Check excluded client IPs/MACs on section if specified
    let exc_ips = parse_combined_items(section, [ "excluded_ips" ]);
    if (length(exc_ips) > 0) {
        for (let exc in exc_ips) {
            if (client_Matches_Entry(exc))
                return null;
        }
    }

    // Check fully_routed_ips (full tunnel for specific client devices)
    let full_ips = parse_combined_items(section, [ "fully_routed_ips" ]);
    if (length(full_ips) > 0) {
        for (let fr in full_ips) {
            if (client_Matches_Entry(fr))
                return { rule_type: "fully_routed_ips", rule_value: fr };
        }
    }

    // Check device restrictions on section if specified
    let dev_ips = parse_combined_items(section, [
        "device_ip", "devices", "device_mac", "source_macs",
        "source_ip_cidr", "source_ip_cidr_text"
    ]);
    let matched_dev = "";
    if (length(dev_ips) > 0) {
        let dev_matched = false;
        for (let dev in dev_ips) {
            if (client_Matches_Entry(dev)) {
                dev_matched = true;
                matched_dev = as_string(dev);
                break;
            }
        }
        if (!dev_matched) return null;
    }

    let query_proto = lc(trim(as_string(proto || "tcp")));
    let proto_matches_filter = function(q_proto, filter_list) {
        for (let raw_p in filter_list) {
            let p = lc(trim(as_string(raw_p)));
            if (p == "")
                continue;
            if (p == q_proto)
                return true;
            if (q_proto == "quic" && p == "udp")
                return true;
            if ((q_proto == "tls" || q_proto == "http" || q_proto == "ssh" || q_proto == "rdp") && p == "tcp")
                return true;
        }
        return false;
    };

    // Check excluded_protocol on section if specified
    let exc_protos = parse_combined_items(section, [ "excluded_protocol" ]);
    if (length(exc_protos) > 0 && proto_matches_filter(query_proto, exc_protos))
        return null;

    // Check protocol restriction on section if specified
    let protos = parse_combined_items(section, [ "protocol" ]);
    let proto_matched = false;
    if (length(protos) > 0) {
        if (!proto_matches_filter(query_proto, protos))
            return null;
        proto_matched = true;
    }

    // Check port restrictions on section if specified
    let ports = parse_combined_items(section, [ "ports", "ports_text", "port" ]);
    let matched_port_spec = "";
    if (length(ports) > 0) {
        if (port <= 0)
            return null;
        let port_matched = false;
        for (let p_spec in ports) {
            p_spec = trim(as_string(p_spec));
            let dash = index(p_spec, "-");
            if (dash <= 0)
                dash = index(p_spec, ":");
            if (dash > 0) {
                let p_start = int(substr(p_spec, 0, dash));
                let p_end = int(substr(p_spec, dash + 1));
                if (port >= p_start && port <= p_end) {
                    port_matched = true;
                    matched_port_spec = p_spec;
                    break;
                }
            } else {
                if (int(p_spec) == port) {
                    port_matched = true;
                    matched_port_spec = p_spec;
                    break;
                }
            }
        }
        if (!port_matched) return null;
    }

    let is_domain = target_info.type == "domain";
    let is_ip = target_info.type == "ipv4" || target_info.type == "ipv6" || target_info.type == "cidr";

    // GeoIP filter on section if configured
    let raw_geo = parse_combined_items(section, [ "geoip_country" ]);
    let geo_countries = [];
    for (let item in raw_geo) {
        item = lc(trim(item));
        if (item == "" || item == "all") continue;
        if (item == "non-ru") item = "ru";
        if (match(item, /^[a-z]{2}$/) != null)
            push(geo_countries, item);
    }
    let geo_mode = lc(trim(as_string(section.geoip_mode || "")));
    if (length(geo_countries) > 0 && geo_mode == "")
        geo_mode = "exclude";

    let geoip_filter_active = length(geo_countries) > 0 && geo_mode != "";
    let check_geo_filter_pass = function() {
        if (!geoip_filter_active) return true;
        let in_country = false;
        for (let cc in geo_countries) {
            if (target_matches_country(target_info, cc, is_domain, is_ip)) {
                in_country = true;
                break;
            }
        }
        if (geo_mode == "exclude" || geo_mode == "exclude_direct")
            return !in_country;
        if (geo_mode == "include" || geo_mode == "include_all")
            return in_country;
        return true;
    };

    let domains = [];
    let suffixes = parse_combined_items(section, [ "domain_suffix", "domain_suffix_text" ]);
    let keywords = parse_combined_items(section, [ "domain_keyword", "domain_keyword_text" ]);
    let regexes = parse_combined_items(section, [ "domain_regex", "domain_regex_text" ]);
    for (let ud in parse_combined_items(section, [ "domain", "domain_text", "user_domains", "user_domains_text" ])) {
        if (substr(ud, 0, 5) == "full:")
            push(domains, substr(ud, 5));
        else if (substr(ud, 0, 7) == "domain:")
            push(suffixes, substr(ud, 7));
        else if (substr(ud, 0, 8) == "keyword:")
            push(keywords, substr(ud, 8));
        else if (substr(ud, 0, 6) == "regex:")
            push(regexes, substr(ud, 6));
        else {
            push(domains, ud);
            push(suffixes, ud);
        }
    }

    // 1. Domain matching
    if (is_domain) {
        // Exact domain
        for (let d in domains) {
            if (domain_matches_exact(target_info.host, d)) {
                if (check_geo_filter_pass())
                    return { rule_type: "domain", rule_value: d };
            }
        }

        // Domain suffix
        for (let s in suffixes) {
            if (domain_matches_suffix(target_info.host, s)) {
                if (check_geo_filter_pass())
                    return { rule_type: "domain_suffix", rule_value: s };
            }
        }

        // Domain keyword
        for (let kw in keywords) {
            if (domain_matches_keyword(target_info.host, kw)) {
                if (check_geo_filter_pass())
                    return { rule_type: "domain_keyword", rule_value: kw };
            }
        }

        // Domain regex
        for (let rx in regexes) {
            if (domain_matches_regex(target_info.host, rx)) {
                if (check_geo_filter_pass())
                    return { rule_type: "domain_regex", rule_value: rx };
            }
        }

        // Community lists
        let comm_lists = parse_combined_items(section, [ "community_lists", "community" ]);
        for (let cs in parse_combined_items(section, [ "community_subnets" ])) {
            if (!is_boolean_flag_token(cs) && index(comm_lists, cs) < 0)
                push(comm_lists, cs);
        }
        for (let comm in comm_lists) {
            if (check_community_domain_match(target_info.host, comm)) {
                if (check_geo_filter_pass())
                    return { rule_type: "community_list", rule_value: comm };
            }
        }

        // Rule set & domain/IP list references
        let rule_sets = parse_combined_items(section, [ "rule_set", "rule_set_with_subnets", "domain_ip_lists", "domain_lists", "custom_domain_lists" ]);
        for (let rs in rule_sets) {
            if (check_custom_reference_match(target_info.host, rs, false) || check_community_domain_match(target_info.host, rs)) {
                if (check_geo_filter_pass())
                    return { rule_type: "rule_set", rule_value: rs };
            }
        }
        let sec_list_hit = check_section_compiled_lists_match(section[".name"], target_info.host, false);
        if (sec_list_hit != null) {
            if (check_geo_filter_pass())
                return { rule_type: "domain_list", rule_value: sec_list_hit };
        }
    }

    // 2. IP matching
    if (is_ip) {
        let ip_cidrs = parse_combined_items(section, [ "ip_cidr", "ip_cidr_text", "ip", "subnets" ]);
        for (let cidr in ip_cidrs) {
            if (ipv4_in_cidr(target_info.host, cidr)) {
                if (check_geo_filter_pass())
                    return { rule_type: "ip_cidr", rule_value: cidr };
            }
        }

        // Community subnets & custom subnet lists
        let comm_sub_raw = section.community_subnets;
        let comm_sub_disabled = (type(comm_sub_raw) == "boolean" && !comm_sub_raw);
        if (!comm_sub_disabled) {
            let comm_sub_vals = parse_items_list(comm_sub_raw);
            if (length(comm_sub_vals) == 1) {
                let flag = lc(trim(as_string(comm_sub_vals[0])));
                if (flag == "0" || flag == "false" || flag == "no" || flag == "off")
                    comm_sub_disabled = true;
            }
        }
        let comm_sub_keys = comm_sub_disabled
            ? [ "rule_set", "rule_set_with_subnets", "domain_ip_lists" ]
            : [ "community_subnets", "community_lists", "community", "rule_set", "rule_set_with_subnets", "domain_ip_lists" ];
        let comm_subnets = parse_combined_items(section, comm_sub_keys);
        for (let comm in comm_subnets) {
            if (check_custom_reference_match(target_info.host, comm, true) || check_community_ip_match(target_info.host, comm)) {
                if (check_geo_filter_pass())
                    return { rule_type: "community_subnets", rule_value: comm };
            }
        }
        let sec_ip_hit = check_section_compiled_lists_match(section[".name"], target_info.host, true);
        if (sec_ip_hit != null) {
            if (check_geo_filter_pass())
                return { rule_type: "subnet_list", rule_value: sec_ip_hit };
        }
    }

    // 3. Match All
    if (section.match_all == "1") {
        if (check_geo_filter_pass())
            return { rule_type: "match_all", rule_value: "all_traffic" };
    }

    // 4. Standalone GeoIP rule (for sections without explicit domain/IP matchers or in closed mode)
    let has_domain_matchers = length(domains) > 0 ||
        length(suffixes) > 0 ||
        length(keywords) > 0 ||
        length(regexes) > 0;
    let has_ip_matchers = length(parse_combined_items(section, [ "ip_cidr", "ip_cidr_text", "ip", "subnets" ])) > 0;
    let has_comm_matchers = length(parse_combined_items(section, [ "community_lists", "community", "community_subnets", "rule_set", "rule_set_with_subnets", "domain_ip_lists", "domain_lists", "custom_domain_lists" ])) > 0;

    if (geoip_filter_active) {
        let is_geo_catch_all = !has_domain_matchers && !has_ip_matchers && !has_comm_matchers;
        let is_closed_geo = (geo_mode == "include_all" || geo_mode == "exclude_direct") && length(geo_countries) > 0;

        if (is_geo_catch_all || is_closed_geo) {
            if (check_geo_filter_pass()) {
                let is_invert = geo_mode == "exclude" || geo_mode == "exclude_direct";
                return {
                    rule_type: is_invert ? "geoip_exclude" : "geoip_include",
                    rule_value: (is_invert ? "!" : "") + join(",", geo_countries)
                };
            }
        }
    }

    // 5. Standalone L4/source matchers (ports, protocol, device/source IP, DSCP, source inbound)
    // when the clause does not specify destination domain/IP/list/GeoIP matchers.
    if (!has_domain_matchers && !has_ip_matchers && !has_comm_matchers && !geoip_filter_active) {
        if (length(ports) > 0 && matched_port_spec != "") {
            return {
                rule_type: proto_matched ? "protocol_port" : "port",
                rule_value: proto_matched ? (query_proto + ":" + matched_port_spec) : matched_port_spec
            };
        }
        if (proto_matched) {
            return {
                rule_type: "protocol",
                rule_value: query_proto
            };
        }
        if (length(dev_ips) > 0 && matched_dev != "") {
            return {
                rule_type: "source_ip",
                rule_value: matched_dev
            };
        }
        let dscp_items = parse_combined_items(section, [ "dscp" ]);
        if (length(dscp_items) > 0) {
            return {
                rule_type: "dscp",
                rule_value: join(",", dscp_items)
            };
        }
        let inb_items = parse_combined_items(section, [ "source_inbounds" ]);
        if (length(inb_items) > 0) {
            return {
                rule_type: "inbound",
                rule_value: join(",", inb_items)
            };
        }
    }

    return null;
}

function evaluate_atomic_clause_match(section, client_info, target_info, port, proto, diag_out) {
    let raw_match = evaluate_atomic_clause_match_inner(section, client_info, target_info, port, proto);
    if (raw_match == null)
        return null;
    if (target_info.type == "domain") {
        let exc_by = find_excluded_domain_match(section, target_info.host);
        if (exc_by != null) {
            if (type(diag_out) == "array") {
                push(diag_out, {
                    section: section[".name"] || "",
                    section_label: section.label || section[".name"] || "",
                    action: as_string(section.action || ""),
                    matched_rule_type: raw_match.rule_type,
                    matched_rule_value: raw_match.rule_value,
                    excluded_by: exc_by
                });
            }
            return null;
        }
    }
    return raw_match;
}

function evaluate_section_match(raw_section, client_info, target_info, port, proto, diag_out) {
    if (type(raw_section) != "object" || raw_section.enabled == "0")
        return null;
    let clauses = connections.section_effective_clauses(raw_section);
    if (length(clauses) == 0)
        clauses = [ effective_section_for_match(raw_section) ];

    for (let clause in clauses) {
        if (!clause[".name"] && raw_section[".name"])
            clause[".name"] = raw_section[".name"];
        if (type(clause.__inverted_conditions) == "array" && length(clause.__inverted_conditions) > 0) {
            let neg_hit = false;
            for (let neg_cond in clause.__inverted_conditions) {
                if (evaluate_atomic_clause_match(neg_cond, client_info, target_info, port, proto) != null) {
                    neg_hit = true;
                    break;
                }
            }
            if (neg_hit)
                continue;
        }
        let m = evaluate_atomic_clause_match(clause, client_info, target_info, port, proto, diag_out);
        if (m != null)
            return m;
    }
    return null;
}

// ─── Outbound Resolution ──────────────────────────────────────────────────────

function query_clash_proxies_map() {
    try {
        let exec = require("core.exec");
        let routing_mod = null;
        try { routing_mod = require("diagnostics.routing"); } catch (e) {}
        let clash_addr = (routing_mod && type(routing_mod.clash_api_url) == "function")
            ? routing_mod.clash_api_url()
            : "127.0.0.1:9090";
        let auth_args = (routing_mod && type(routing_mod.clash_auth_args) == "function")
            ? routing_mod.clash_auth_args()
            : [];
        let args = [ "curl", "-s", "--max-time", "1" ];
        for (let a in auth_args)
            push(args, a);
        push(args, "http://" + clash_addr + "/proxies");
        let raw = exec.command_output_from_args(args);
        if ((!raw || raw == "") && clash_addr != "127.0.0.1:9090") {
            let fallback_args = [ "curl", "-s", "--max-time", "1" ];
            for (let a in auth_args)
                push(fallback_args, a);
            push(fallback_args, "http://127.0.0.1:9090/proxies");
            raw = exec.command_output_from_args(fallback_args);
        }
        if (raw && raw != "") {
            let parsed = json(raw);
            if (type(parsed) == "object" && type(parsed.proxies) == "object")
                return parsed.proxies;
        }
    } catch (e) {}
    return {};
}

function resolve_outbound_node(matched_section, matched_action, uci_cfg) {
    if (matched_action == "bypass" || (!matched_section && matched_action == "direct")) {
        return {
            group_tag: "bypass-out",
            group_type: "direct",
            selected_node: "Direct WAN Gateway",
            node_type: "direct",
            server_address: "WAN",
            server_port: 0,
            transport: "native"
        };
    }

    if (matched_action == "block") {
        return {
            group_tag: "block",
            group_type: "reject",
            selected_node: "Blackhole",
            node_type: "reject",
            server_address: "0.0.0.0",
            server_port: 0,
            transport: "none"
        };
    }

    if (matched_action == "desync") {
        let d_preset = matched_section ? lc(trim(as_string(matched_section.desync_preset || ""))) : "";
        let d_mode = (d_preset != "" && d_preset != "custom")
            ? d_preset
            : (matched_section ? lc(trim(as_string(matched_section.desync_mode || "auto"))) : "auto");
        return {
            group_tag: matched_section ? (matched_section[".name"] + "-out") : "desync-out",
            group_type: "desync",
            selected_node: matched_section ? (matched_section[".name"] + "-desync") : "desync-out",
            node_type: "desync",
            server_address: "WAN",
            server_port: 443,
            transport: d_mode
        };
    }

    if (matched_action == "dns") {
        let sec_n = matched_section ? matched_section[".name"] : "custom";
        let d_type = matched_section ? lc(trim(as_string(matched_section.dns_type || "udp"))) : "udp";
        let d_srvs = matched_section ? parse_items_list(matched_section.dns_server || matched_section.routed_dns_servers) : [];
        let d_srv_str = length(d_srvs) > 0 ? join(", ", d_srvs) : "Custom DNS";
        return {
            group_tag: sec_n + "-dns-server",
            group_type: "dns",
            selected_node: d_srv_str + " -> direct-out",
            node_type: "dns (" + d_type + ")",
            server_address: d_srv_str,
            server_port: 53,
            transport: d_type
        };
    }

    if (matched_action == "hosts") {
        let sec_n = matched_section ? matched_section[".name"] : "hosts";
        return {
            group_tag: sec_n + " (hosts)",
            group_type: "hosts",
            selected_node: "Static Hosts -> direct-out",
            node_type: "hosts",
            server_address: "dnsmasq / hosts",
            server_port: 53,
            transport: "local"
        };
    }

    // Proxy / Connection action: resolve from active runtime config and Clash API
    let sec_name = matched_section ? matched_section[".name"] : "default";
    let group_tag = sec_name + "-out";
    let group_type = "selector";

    if (matched_action == "group") {
        group_tag = sec_name + "-out";
        group_type = "selector";
    } else if (uci_cfg && type(uci_cfg.sections) == "array") {
        for (let gsec in uci_cfg.sections) {
            if (gsec.enabled == "0" || gsec.action != "group")
                continue;
            let members = type(gsec.group_members) == "array"
                ? gsec.group_members
                : (gsec.group_members ? split(trim(as_string(gsec.group_members)), /[ \t,]+/) : []);
            let in_group = false;
            for (let m in members) {
                if (trim(as_string(m)) == sec_name) {
                    in_group = true;
                    break;
                }
            }
            if (in_group) {
                group_tag = gsec[".name"] + "-out";
                group_type = "selector";
                break;
            }
        }
    }

    let selector_state = common.read_json_file("/etc/tachyon/selector_state.json") ||
                         common.read_json_file("/tmp/tachyon_selector_state.json") || {};

    let cfg_path = getenv("TACHYON_CORE_CONFIG_PATH") ||
                   ((uci_cfg && type(uci_cfg.settings) == "object" && uci_cfg.settings.config_path) ? as_string(uci_cfg.settings.config_path) : "");
    let sb_config_raw = (cfg_path != "" ? fs.readfile(cfg_path) : null) ||
                        fs.readfile("/etc/tachyon-core/config.json");
    let sb_cfg_inline = (uci_cfg && type(uci_cfg._sb_cfg) == "object") ? uci_cfg._sb_cfg : null;
    if (sb_config_raw || sb_cfg_inline) {
        try {
            let sb_cfg = sb_cfg_inline || json(sb_config_raw);
            let outbounds_by_tag = {};
            for (let ob in (sb_cfg.outbounds || [])) {
                if (type(ob) == "object" && ob.tag)
                    outbounds_by_tag[ob.tag] = ob;
            }
            for (let ep in (sb_cfg.endpoints || [])) {
                if (type(ep) == "object" && ep.tag)
                    outbounds_by_tag[ep.tag] = ep;
            }

            let clash_proxies = (uci_cfg && type(uci_cfg._clash_proxies) == "object")
                ? uci_cfg._clash_proxies
                : query_clash_proxies_map();
            let curr_tag = group_tag;
            if (!outbounds_by_tag[curr_tag] && type(sb_cfg.route) == "object" && sb_cfg.route.final && outbounds_by_tag[sb_cfg.route.final])
                curr_tag = sb_cfg.route.final;

            let visited = {};
            let resolved_group_type = group_type;
            let resolved_group_tag = curr_tag;

            let build_leaf_result = function(ob, fallback_tag, grp_tag, grp_type) {
                let otype = lc(as_string(ob.type || ""));
                let peer0 = (type(ob.peers) == "array" && length(ob.peers) > 0 && type(ob.peers[0]) == "object") ? ob.peers[0] : null;
                let transport = "plain";
                if (type(ob.tls) == "object" && ob.tls.enabled)
                    transport = (type(ob.tls.reality) == "object" && ob.tls.reality.enabled) ? "reality" : "tls";
                else if (type(ob.transport) == "object" && ob.transport.type)
                    transport = as_string(ob.transport.type);
                else if (otype == "desync")
                    transport = as_string(ob.preset || ob.mode || "desync");
                else if (otype == "wireguard")
                    transport = (ob.jc || ob.s1 || (peer0 && (peer0.jc || peer0.s1))) ? "awg" : "udp";
                else if (otype == "fptn" || otype == "hysteria2" || otype == "tuic" || otype == "anytls" || otype == "naive" || otype == "masque")
                    transport = "tls";

                let srv_addr = ob.server || ob.address || (peer0 ? (peer0.address || peer0.server) : null) || "127.0.0.1";
                if (type(srv_addr) == "array")
                    srv_addr = length(srv_addr) > 0 ? as_string(srv_addr[0]) : "127.0.0.1";
                let srv_port = int(ob.server_port || ob.port || (peer0 ? (peer0.port || peer0.server_port) : 0) || (otype == "wireguard" ? 51820 : 443));

                return {
                    group_tag: grp_tag,
                    group_type: grp_type,
                    selected_node: ob.tag || fallback_tag,
                    node_type: otype || "proxy",
                    server_address: as_string(srv_addr),
                    server_port: srv_port,
                    transport: transport
                };
            };

            for (let depth = 0; depth < 8; depth++) {
                if (!curr_tag || visited[curr_tag])
                    break;
                visited[curr_tag] = true;
                let ob = outbounds_by_tag[curr_tag];
                if (!ob)
                    break;
                let otype = lc(as_string(ob.type || ""));
                if (otype == "selector" || otype == "urltest") {
                    resolved_group_type = otype;
                    resolved_group_tag = curr_tag;
                    let cp = clash_proxies[curr_tag];
                    let next_tag = (type(cp) == "object" && cp.now) ? as_string(cp.now) : "";
                    if (next_tag == "" && selector_state[curr_tag])
                        next_tag = as_string(selector_state[curr_tag]);
                    if (next_tag == "" && ob["default"])
                        next_tag = as_string(ob["default"]);
                    if (next_tag == "" && type(ob.outbounds) == "array" && length(ob.outbounds) > 0)
                        next_tag = as_string(ob.outbounds[0]);
                    if (next_tag == "")
                        break;
                    curr_tag = next_tag;
                    continue;
                }

                // Leaf outbound or endpoint reached
                return build_leaf_result(ob, curr_tag, resolved_group_tag, resolved_group_type);
            }

            // Scoped fallback: only consider concrete outbounds/endpoints belonging to the matched section prefix
            let sec_prefix = sec_name + "-";
            let all_runtime_nodes = [];
            for (let outb in (sb_cfg.outbounds || []))
                push(all_runtime_nodes, outb);
            for (let ep in (sb_cfg.endpoints || []))
                push(all_runtime_nodes, ep);

            for (let outb in all_runtime_nodes) {
                if (type(outb) != "object")
                    continue;
                let otype = lc(as_string(outb.type || ""));
                let otag = as_string(outb.tag || "");
                if (otype != "direct" && otype != "dns" && otype != "block" && otype != "selector" && otype != "urltest" &&
                    substr(otag, 0, length(sec_prefix)) == sec_prefix) {
                    return build_leaf_result(outb, otag, resolved_group_tag || group_tag, resolved_group_type || group_type);
                }
            }

            if (length(all_runtime_nodes) > 0 && outbounds_by_tag[group_tag] != null) {
                return {
                    group_tag: resolved_group_tag || group_tag,
                    group_type: resolved_group_type || group_type,
                    selected_node: curr_tag != "" ? curr_tag : (group_tag + " (unresolved)"),
                    node_type: "unresolved",
                    server_address: "unresolved",
                    server_port: 0,
                    transport: "unknown"
                };
            }
        } catch (e) {}
    }

    // Fallback to UCI modular outbound_sources / balancers / outbound nodes if runtime config is not generated yet
    let sources_map = (uci_cfg && type(uci_cfg.outbound_sources) == "object") ? uci_cfg.outbound_sources : {};
    let balancers_map = (uci_cfg && type(uci_cfg.balancers) == "object") ? uci_cfg.balancers : {};
    if (matched_section) {
        let bal_refs = parse_items_list(matched_section.balancer_refs);
        if (length(bal_refs) > 0) {
            let first_bal = balancers_map[bal_refs[0]];
            if (type(first_bal) == "object")
                group_type = lc(trim(as_string(first_bal.balancer_type || "urltest")));
        }
        let src_refs = parse_items_list(matched_section.outbound_source_refs);
        if (matched_action == "group" && length(src_refs) == 0 && uci_cfg && type(uci_cfg.sections) == "array") {
            let g_members = parse_items_list(matched_section.group_members);
            for (let gm in g_members) {
                for (let s_obj in uci_cfg.sections) {
                    if (s_obj[".name"] == gm) {
                        for (let sref in parse_items_list(s_obj.outbound_source_refs))
                            if (index(src_refs, sref) < 0)
                                push(src_refs, sref);
                    }
                }
            }
        }
        for (let sref in src_refs) {
            let src = sources_map[sref];
            if (type(src) != "object" || src.enabled == "0")
                continue;
            let st = lc(trim(as_string(src.source_type || "subscription")));
            let s_label = src.name || src.label || sref;
            let s_addr = src.interface || src.url || "subscription";
            return {
                group_tag: group_tag,
                group_type: group_type,
                selected_node: s_label,
                node_type: st,
                server_address: s_addr,
                server_port: 443,
                transport: st == "interface" ? "interface" : "tls"
            };
        }
    }

    let nodes = (uci_cfg && type(uci_cfg.nodes) == "array") ? uci_cfg.nodes : [];
    let selected_tag = selector_state[group_tag] || selector_state[sec_name] || null;
    let found_node = null;
    if (selected_tag != null) {
        for (let n in nodes) {
            if (n[".name"] == selected_tag || n.tag == selected_tag || n.label == selected_tag) {
                found_node = n;
                break;
            }
        }
    }
    if (!found_node && length(nodes) > 0)
        found_node = nodes[0];

    let node_name = found_node ? (found_node.label || found_node.tag || found_node[".name"]) : "Default-Proxy-Node";
    let node_proto = found_node ? (found_node.type || found_node.proto || "vless") : "vless";
    let node_server = found_node ? (found_node.server || found_node.address || "remote.server.net") : "proxy.example.com";
    let node_port = found_node ? int(found_node.port || found_node.server_port || 443) : 443;
    let node_transport = "tls";
    if (found_node && (found_node.reality == "1" || found_node.tls == "reality")) node_transport = "reality";

    return {
        group_tag: group_tag,
        group_type: group_type,
        selected_node: node_name,
        node_type: node_proto,
        server_address: node_server,
        server_port: node_port,
        transport: node_transport
    };
}

// ─── Core Routing Explainer Implementation ────────────────────────────────────

function is_supported_section_action(action) {
    let a = lc(trim(as_string(action || "")));
    if (a == "")
        return false;
    let supported = {
        connection: true, proxy: true, outbound: true, vpn: true,
        awg: true, warp: true, anytls: true, snell: true, mieru: true, naive: true,
        sudoku: true, masque: true, openvpn: true, openconnect: true,
        tewfai: true, csqtt: true, trusttunnel: true, mtproto: true,
        shadowtls: true, desync: true, chain: true, tailscale: true,
        bypass: true, block: true, dns: true, hosts: true,
        wdtt: true, fptn: true, group: true
    };
    return supported[a] == true;
}

function load_quarantined_sections(options) {
    let out = {};
    options = options || {};

    let merge_entry = function(raw_entry) {
        if (type(raw_entry) == "array") {
            for (let item in raw_entry) {
                if (type(item) == "object") {
                    let s = trim(as_string(item.section || item.name || item[".name"] || ""));
                    if (s != "" && !out[s])
                        out[s] = trim(as_string(item.reason || item.error || "quarantined"));
                } else {
                    let s = trim(as_string(item || ""));
                    if (s != "" && !out[s])
                        out[s] = "quarantined";
                }
            }
        } else if (type(raw_entry) == "object") {
            if (type(raw_entry.sections) == "array") {
                for (let item in raw_entry.sections) {
                    if (type(item) == "object") {
                        let s = trim(as_string(item.section || item.name || item[".name"] || ""));
                        if (s != "" && !out[s])
                            out[s] = trim(as_string(item.reason || item.error || "quarantined"));
                    } else {
                        let s = trim(as_string(item || ""));
                        if (s != "" && !out[s])
                            out[s] = "quarantined";
                    }
                }
            } else {
                for (let k, v in raw_entry) {
                    let s = trim(as_string(k || ""));
                    if (s != "" && !out[s])
                        out[s] = trim(as_string(v || "quarantined"));
                }
            }
        }
    };

    if (options.quarantined_sections != null) {
        merge_entry(options.quarantined_sections);
        return out;
    }

    let q_files = [
        getenv("TACHYON_VALIDATOR_QUARANTINED_FILE") || "/var/run/tachyon/validator-quarantined.json",
        getenv("TACHYON_SECTION_ERRORS_FILE") || "/var/run/tachyon/section-errors.json"
    ];
    for (let path in q_files) {
        let parsed = common.read_json_file(path);
        if (parsed != null)
            merge_entry(parsed);
    }

    return out;
}

function explain_route(client_in, target_in, port_in, proto_in, options) {
    options = options || {};
    let target_parsed = normalize_target_input(target_in);
    let target_host = target_parsed.host;
    if (target_host == "" || target_host == "tcp" || target_host == "udp" || target_host == "icmp") {
        return {
            success: false,
            error: "Target host or destination address is required (usage: tachyon route_explain <client_ip> <target_domain_or_ip> [port] [tcp|udp])"
        };
    }

    let port = int(port_in || target_parsed.port);
    if (port <= 0 || port > 65535) {
        port = target_parsed.port > 0 ? target_parsed.port : 443;
    }
    let proto = lc(trim(as_string(proto_in || target_parsed.proto || "tcp")));
    if (proto == "") proto = "tcp";

    // Detect target type
    let target_type = "domain";
    if (core_ip.valid_ipv4(target_host, false, false)) target_type = "ipv4";
    else if (core_ip.valid_ipv4_cidr(target_host, false)) target_type = "cidr";
    else if (core_ip.valid_ipv6(target_host)) target_type = "ipv6";
    else if (core_ip.valid_ipv6_cidr(target_host)) target_type = "cidr";

    let target_info = {
        host: target_host,
        type: target_type,
        port: port,
        proto: proto,
        is_private: is_private_ip(target_host),
        is_fakeip: is_fakeip_ipv4(target_host)
    };

    let uci_cfg = type(options.uci_cfg) == "object" ? options.uci_cfg : load_uci_tachyon_config();
    if (type(options.uci_cfg) == "object") {
        let cond_arr = [];
        if (type(uci_cfg.conditions) == "object") {
            for (let cid, cobj in uci_cfg.conditions) {
                if (type(cobj) != "object")
                    continue;
                let item = {};
                for (let k, v in cobj)
                    item[k] = v;
                if (!item[".name"])
                    item[".name"] = cid;
                push(cond_arr, item);
            }
        } else if (type(uci_cfg.conditions) == "array") {
            cond_arr = uci_cfg.conditions;
        }
        connections.set_item_sections_from_data({ condition: cond_arr });
    }
    let settings = uci_cfg.settings || {};
    let eff_v6 = common.resolve_effective_ipv6_state(settings, null);
    let fakeip4_range = as_string(settings.fakeip_inet4_range || "198.18.0.0/15");
    let fakeip6_range = as_string(settings.fakeip_inet6_range || "fc00::/18");
    if (target_info.type == "ipv4" && ipv4_in_cidr(target_host, fakeip4_range)) {
        target_info.is_fakeip = true;
        target_info.is_private = false;
    } else if (target_info.type == "ipv6" && is_fakeip_ipv6(target_host, fakeip6_range)) {
        target_info.is_fakeip = true;
        target_info.is_private = false;
    }
    let active_engine = "tachyon-core";
    let fakeip_enabled = common.is_fakeip_enabled(settings);
    let proxy_mode = lc(trim(as_string(settings.proxy_mode || "")));
    let proxy_inbound = (proxy_mode == "tun") ? "tun-in" : "tproxy-in";

    let client_info = classify_client(client_in, uci_cfg);

    // ─── Stage 1: Client Classification ───────────────────────────────────────
    let stage1 = {
        stage: 1,
        name: "client_classification",
        client: client_info.raw || client_info.ip,
        ip: client_info.ip,
        mac: client_info.mac,
        client_type: client_info.type,
        is_excluded: client_info.is_excluded,
        details: client_info.is_excluded
            ? "Client is explicitly excluded in Tachyon settings (matched: " + client_info.exclusion_match + ")."
            : (client_info.is_router
                ? "Traffic originates locally from router host (output chain)."
                : "Client is an active LAN host (prerouting chain).")
    };

    // ─── Stage 2: Target Classification ───────────────────────────────────────
    let stage2 = {
        stage: 2,
        name: "target_classification",
        target: target_info.host,
        target_type: target_info.type,
        port: port,
        proto: proto,
        is_private_ip: target_info.is_private,
        is_fakeip: target_info.is_fakeip,
        details: target_info.is_private
            ? "Target is a private/local RFC1918 or ULA/link-local address (in localv4 / localv6 set)."
            : (target_info.is_fakeip
                ? "Target is an active synthetic FakeIP in pool " + (target_info.type == "ipv6" ? fakeip6_range : fakeip4_range) + "."
                : "Target is a public " + target_info.type + ".")
    };

    // Case A: Client is excluded -> Direct WAN
    if (client_info.is_excluded) {
        let verdict = "direct";
        let stage3 = {
            stage: 3,
            name: "section_matching",
            matched_section: null,
            rule_type: "client_bypass",
            rule_value: client_info.exclusion_match,
            action: "bypass",
            details: "Section matching skipped because client is in the exclusion list."
        };
        let stage4 = {
            stage: 4,
            name: "dns_decision",
            mode: "direct",
            resolver: "Local Upstream / ISP",
            details: "DNS queries from excluded client bypass Tachyon interception."
        };
        let stage5 = {
            stage: 5,
            name: "nftables_interception",
            table: NFT_TABLE_NAME,
            chain: "prerouting",
            intercepted: false,
            fwmark: "none",
            action: "accept",
            details: "Matched tachyon_bypass_clients set; accepted immediately without fwmark."
        };
        let stage6 = {
            stage: 6,
            name: "policy_routing",
            table: "main",
            ip_rule: "lookup main priority 32766",
            route: "default via WAN gateway dev wan",
            details: "Unmarked packet routed directly via kernel main routing table to WAN."
        };
        let stage7 = {
            stage: 7,
            name: "engine_outbound",
            engine: active_engine,
            engaged: false,
            outbound_tag: "direct",
            selected_node: "Native WAN",
            details: "Core proxy engine not engaged; line-rate native forwarding."
        };

        return {
            success: true,
            query: {
                client: client_info.raw || client_info.ip,
                target: target_info.host,
                port: port,
                proto: proto
            },
            verdict: verdict,
            matched_section: null,
            matched_rule: {
                type: "client_exclusion",
                value: client_info.exclusion_match,
                section: "settings",
                action: "bypass"
            },
            stages: {
                "1_client_classification": stage1,
                "2_target_classification": stage2,
                "3_section_matching": stage3,
                "4_dns_decision": stage4,
                "5_nftables_interception": stage5,
                "6_policy_routing": stage6,
                "7_engine_outbound": stage7
            },
            explanation: {
                en: "Client " + (client_info.raw || client_info.ip) + " is listed in excluded_clients. Traffic to " + target_info.host + ":" + port + " bypasses Tachyon at nftables prerouting and is routed directly to WAN.",
                ru: "Устройство " + (client_info.raw || client_info.ip) + " указано в списке исключений (excluded_clients). Трафик к " + target_info.host + ":" + port + " обходит прокси на этапе nftables prerouting и направляется напрямую в WAN."
            }
        };
    }

    // Case B: Target is Private IP -> Local LAN
    if (target_info.is_private) {
        let verdict = "local";
        let stage3 = {
            stage: 3,
            name: "section_matching",
            matched_section: null,
            rule_type: "private_ip",
            rule_value: target_info.host,
            action: "direct",
            details: "Target belongs to RFC1918 / local network space; proxy rules bypassed."
        };
        let stage4 = {
            stage: 4,
            name: "dns_decision",
            mode: "local",
            resolver: "LAN / dnsmasq",
            details: "Local IP address; no external DNS resolution required."
        };
        let stage5 = {
            stage: 5,
            name: "nftables_interception",
            table: NFT_TABLE_NAME,
            chain: "prerouting",
            intercepted: false,
            fwmark: "none",
            action: "return",
            details: "Matched @localv4 / @localv6 set; returned to kernel bridge/routing without mark."
        };
        let stage6 = {
            stage: 6,
            name: "policy_routing",
            table: "main",
            ip_rule: "lookup main priority 32766",
            route: "LAN subnet dev br-lan",
            details: "Local delivery directly across LAN bridge without tunneling."
        };
        let stage7 = {
            stage: 7,
            name: "engine_outbound",
            engine: active_engine,
            engaged: false,
            outbound_tag: "local",
            selected_node: "Local LAN",
            details: "Direct LAN switching / routing without proxy overhead."
        };

        return {
            success: true,
            query: {
                client: client_info.raw || client_info.ip,
                target: target_info.host,
                port: port,
                proto: proto
            },
            verdict: verdict,
            matched_section: null,
            matched_rule: {
                type: "local_ip",
                value: target_info.host,
                section: "localv4",
                action: "direct"
            },
            stages: {
                "1_client_classification": stage1,
                "2_target_classification": stage2,
                "3_section_matching": stage3,
                "4_dns_decision": stage4,
                "5_nftables_interception": stage5,
                "6_policy_routing": stage6,
                "7_engine_outbound": stage7
            },
            explanation: {
                en: "Target " + target_info.host + " is a private/local IP address in RFC1918 / localv4 set. Traffic is delivered directly over the LAN.",
                ru: "Целевой адрес " + target_info.host + " является приватным/локальным адресом (RFC1918 / сет localv4). Трафик передается напрямую в локальной сети."
            }
        };
    }

    // ─── Stage 3: Section & Rule Matching ─────────────────────────────────────
    let quarantined_map = load_quarantined_sections(options);
    let quarantined_matches = [];
    let seen_quarantined = {};
    let matched_section = null;
    let matched_rule = null;
    let excluded_matches = [];

    let is_dns_domain_rule = function(res) {
        return res != null && (res.rule_type == "domain" || res.rule_type == "domain_suffix" || res.rule_type == "domain_keyword" || res.rule_type == "domain_regex");
    };

    // Mirrors generator_routes.fail_closed_exclusion_subrules: a DNS section's
    // direct rule steps aside for anything an enabled Fail-Closed section matches
    // explicitly, and still outranks a catch-all (match_all) section.
    let fail_closed_claims_target = function() {
        for (let other in uci_cfg.sections) {
            if (type(other) != "object")
                continue;
            let other_action = lc(trim(as_string(other.action || "")));
            if (other_action == "dns" || other_action == "block" || other_action == "bypass" || other_action == "hosts")
                continue;
            let enabled = lc(trim(as_string(other.enabled != null ? other.enabled : "1")));
            if (enabled == "0" || enabled == "false" || enabled == "no" || enabled == "off")
                continue;
            if (lc(trim(as_string(other.fail_policy || ""))) != "block")
                continue;
            let res = evaluate_section_match(other, client_info, target_info, port, proto, []);
            if (res != null && res.rule_type != "match_all")
                return true;
        }
        return false;
    };

    let check_quarantine = function(sec, sec_key, raw_action) {
        let q_reason = sec_key != "" ? (quarantined_map[sec_key] || null) : null;
        if (!q_reason && raw_action != "" && !is_supported_section_action(raw_action))
            q_reason = "unsupported action '" + raw_action + "'";
        if (q_reason) {
            if (!seen_quarantined[sec_key] && evaluate_section_match(sec, client_info, target_info, port, proto, []) != null) {
                push(quarantined_matches, {
                    section: sec_key || "(unnamed)",
                    action: raw_action != "" ? raw_action : "unknown",
                    reason: as_string(q_reason)
                });
            }
            if (sec_key != "")
                seen_quarantined[sec_key] = true;
            return true;
        }
        return false;
    };

    // Pass 1: priority routing rules emitted before proxy sections (block, bypass, dns domain direct rules)
    for (let sec in uci_cfg.sections) {
        let sec_key = type(sec) == "object" ? as_string(sec[".name"] || "") : "";
        let raw_action = type(sec) == "object" ? lc(trim(as_string(sec.action || ""))) : "";
        if (raw_action != "block" && raw_action != "bypass" && raw_action != "dns")
            continue;
        if (check_quarantine(sec, sec_key, raw_action))
            continue;

        if (raw_action == "dns") {
            if (target_info.type != "domain")
                continue;
            let match_res = evaluate_section_match(sec, client_info, target_info, port, proto, excluded_matches);
            if (is_dns_domain_rule(match_res) && !fail_closed_claims_target()) {
                matched_section = sec;
                matched_rule = match_res;
                break;
            }
            continue;
        }

        let match_res = evaluate_section_match(sec, client_info, target_info, port, proto, excluded_matches);
        if (match_res != null) {
            matched_section = sec;
            matched_rule = match_res;
            break;
        }
    }

    // Pass 2: standard routing sections (connection, proxy, desync, etc.) and unsupported actions
    if (matched_section == null) {
        for (let sec in uci_cfg.sections) {
            let sec_key = type(sec) == "object" ? as_string(sec[".name"] || "") : "";
            let raw_action = type(sec) == "object" ? lc(trim(as_string(sec.action || ""))) : "";
            if (raw_action == "block" || raw_action == "bypass" || raw_action == "dns")
                continue;
            if (check_quarantine(sec, sec_key, raw_action))
                continue;

            let match_res = evaluate_section_match(sec, client_info, target_info, port, proto, excluded_matches);
            if (match_res != null) {
                matched_section = sec;
                matched_rule = match_res;
                break;
            }
        }
    }

    // Pass 3: non-domain DNS sections fallback (community_lists, fully_routed_ips, etc.)
    if (matched_section == null) {
        for (let sec in uci_cfg.sections) {
            let sec_key = type(sec) == "object" ? as_string(sec[".name"] || "") : "";
            let raw_action = type(sec) == "object" ? lc(trim(as_string(sec.action || ""))) : "";
            if (raw_action != "dns")
                continue;
            if (sec_key != "" && seen_quarantined[sec_key])
                continue;

            let match_res = evaluate_section_match(sec, client_info, target_info, port, proto, excluded_matches);
            if (match_res != null) {
                matched_section = sec;
                matched_rule = match_res;
                break;
            }
        }
    }

    let section_name = matched_section ? matched_section[".name"] : null;
    let section_label = matched_section ? (matched_section.label || matched_section[".name"]) : null;
    let action = matched_section ? resolve_effective_section_action(matched_section, uci_cfg) : "direct";
    let is_direct_route = (action == "bypass") || (!matched_section && action == "direct");

    let q_prefix_en = "";
    if (length(quarantined_matches) > 0) {
        let q_parts = [];
        for (let qm in quarantined_matches) {
            push(q_parts, "Quarantined section '" + qm.section + "' skipped (" + qm.reason + ").");
        }
        q_prefix_en = join(" ", q_parts) + " ";
    }

    let excl_prefix_en = "";
    if (length(excluded_matches) > 0) {
        let excl_parts = [];
        for (let em in excluded_matches) {
            push(excl_parts, "Excluded from section '" + em.section + "' (" + em.matched_rule_type + " '" + em.matched_rule_value + "') by excluded_domains ('" + em.excluded_by + "').");
        }
        excl_prefix_en = join(" ", excl_parts) + " ";
    }

    let stage3 = {
        stage: 3,
        name: "section_matching",
        matched_section: section_name,
        section_label: section_label,
        action: action,
        rule_type: matched_rule ? matched_rule.rule_type : "default_fallback",
        rule_value: matched_rule ? matched_rule.rule_value : "none",
        details: q_prefix_en + excl_prefix_en + (matched_section
            ? "Matched section '" + section_name + "' (" + action + ") by " + matched_rule.rule_type + " '" + matched_rule.rule_value + "'."
            : "No explicit section matched. Evaluated under default fallback routing rule.")
    };
    if (length(quarantined_matches) > 0)
        stage3.quarantined_sections = quarantined_matches;
    if (length(excluded_matches) > 0)
        stage3.excluded_sections = excluded_matches;

    // ─── Stage 4: DNS Resolution Decision ─────────────────────────────────────
    let dns_mode = "direct";
    let dns_resolver = "Upstream DNS";
    let dns_details = "";

    if (target_info.type == "domain") {
        if (is_direct_route) {
            dns_mode = "direct";
            dns_resolver = "Standard Upstream / DoH";
            dns_details = "Domain is routed direct; resolved via standard system DNS forwarders.";
        } else if (action == "hosts") {
            dns_mode = "hosts";
            dns_resolver = "dnsmasq dns_hosts";
            dns_details = "Domain matches a static hosts override rule.";
        } else if (action == "dns") {
            let dns_type_str = uc(trim(as_string(matched_section ? (matched_section.dns_type || "udp") : "udp")));
            let dns_srvs = matched_section ? parse_items_list(matched_section.dns_server || matched_section.routed_dns_servers) : [];
            let dns_srvs_str = length(dns_srvs) > 0 ? join(", ", dns_srvs) : "custom DNS";
            let dns_tag = (section_name || "custom") + "-dns-server";
            let dns_detour_str = (matched_section && matched_section.dns_detour_enabled == "1" && matched_section.dns_detour_section)
                ? (" via " + matched_section.dns_detour_section + "-out")
                : "";
            dns_mode = "custom_dns";
            dns_resolver = dns_tag + " (" + dns_type_str + ": " + dns_srvs_str + dns_detour_str + ")";
            dns_details = "Domain matches DNS section '" + section_name + "'. Resolved via custom DNS server " + dns_srvs_str + " (" + dns_type_str + ")" + dns_detour_str + " without FakeIP allocation.";
        } else if (fakeip_enabled) {
            let core_dns_label = "tachyon-core";
            dns_mode = "fakeip";
            dns_resolver = core_dns_label + " FakeIP (127.0.0.42:53)";
            dns_details = eff_v6.ipv6_active
                ? "Domain resolved by " + core_dns_label + " FakeIP resolver (inbound: " + proxy_inbound + "). Synthetic IPv4 allocated in " + fakeip4_range + " and synthetic IPv6 in " + fakeip6_range + " (IPv6 state: " + eff_v6.effective + ")."
                : "Domain resolved by " + core_dns_label + " FakeIP resolver (inbound: " + proxy_inbound + "). Synthetic IPv4 allocated in " + fakeip4_range + "; AAAA queries receive NOERROR empty response (IPv6 state: " + eff_v6.effective + ").";
        } else {
            let core_dns_label = "tachyon-core";
            dns_mode = "tachyon_dns";
            dns_resolver = "dnsmasq -> " + core_dns_label + " (127.0.0.42:53)";
            dns_details = eff_v6.ipv6_active
                ? "Domain resolved via proxy DNS (strategy: " + eff_v6.runtime_dns_strategy + "). Resolved IPs populate nftables sets."
                : "Domain resolved via proxy DNS (strategy: " + eff_v6.runtime_dns_strategy + "; AAAA suppressed with NOERROR). Resolved IPs populate nftables set 'tachyon_target_v4'.";
        }
    } else {
        dns_mode = "none";
        dns_resolver = "none";
        dns_details = "Target provided as an IP address; DNS lookup skipped.";
    }

    let stage4 = {
        stage: 4,
        name: "dns_decision",
        mode: dns_mode,
        resolver: dns_resolver,
        fakeip_active: (action == "dns" || action == "hosts" || is_direct_route) ? false : fakeip_enabled,
        ipv6_effective_state: eff_v6.effective,
        runtime_dns_strategy: eff_v6.runtime_dns_strategy,
        details: dns_details
    };

    // ─── Stage 5: nftables Interception ───────────────────────────────────────
    let nft_intercepted = false;
    let nft_mark = "none";
    let nft_action = "accept";
    let nft_details = "";
    let ip_ver_match = target_info.type == "ipv6" ? "ip6" : "ip";

    if (target_info.type == "ipv6" && !target_info.is_private && eff_v6.leak_guard_active && !target_info.is_fakeip) {
        nft_intercepted = true;
        nft_mark = "drop";
        nft_action = "drop (tachyon-ipv6-leak-guard)";
        nft_details = "Blocked by IPv6 leak-guard rule (tachyon-ipv6-leak-guard) because effective IPv6 state is leak_guard.";
    } else if (is_direct_route) {
        nft_intercepted = false;
        nft_mark = "none";
        if (section_name && (matched_rule.rule_type == "port" || matched_rule.rule_type == "protocol_port")) {
            let set_label = "@tachyon_rule_" + section_name + "_ports";
            let l4_p = (proto == "udp" || proto == "quic") ? "udp" : "tcp";
            nft_action = l4_p + " dport " + set_label + " counter accept";
            nft_details = "Accepted directly in priority_rules (" + l4_p + " dport " + set_label + " counter accept) and forwarded to WAN without TProxy interception.";
        } else if (section_name && (matched_rule.rule_type == "source_ip" || matched_rule.rule_type == "fully_routed_ips")) {
            let set_label = "@tachyon_rule_" + section_name + "_sources";
            nft_action = ip_ver_match + " saddr " + set_label + " counter accept";
            nft_details = "Accepted directly in priority_rules (" + ip_ver_match + " saddr " + set_label + " counter accept) and forwarded to WAN without TProxy interception.";
        } else {
            let set_label = section_name ? ("@tachyon_rule_" + section_name + "_subnets") : "default direct";
            nft_action = section_name ? (ip_ver_match + " daddr " + set_label + " counter accept") : "accept (no mark)";
            nft_details = section_name
                ? "Accepted directly in priority_rules (" + set_label + " counter accept) and forwarded to WAN without TProxy interception."
                : "Unmarked packet passes through mangle chain and is forwarded directly to WAN.";
        }
    } else if (action == "dns" || action == "hosts") {
        nft_intercepted = false;
        nft_mark = "none";
        nft_action = "accept (DNS-only section)";
        nft_details = action == "dns"
            ? "DNS section only routes DNS queries (port 53 -> " + (section_name || "custom") + "-dns-server). Data traffic to the resolved IP is not added to TProxy sets and goes directly to WAN."
            : "Static hosts section only overrides DNS resolution. Data traffic to the mapped IP goes directly to WAN.";
    } else if (action == "block") {
        nft_intercepted = true;
        nft_mark = "none";
        nft_action = "reject with icmp type admin-prohibited";
        nft_details = "Blocked at firewall boundary by admin reject rule.";
    } else {
        // Proxy / native desync action (tachyon-core)
        nft_intercepted = true;
        nft_mark = NFT_FAKEIP_MARK;
        nft_action = "meta mark set " + NFT_FAKEIP_MARK + " tproxy to :" + CORE_TPROXY_INBOUND_PORT + " accept";
        nft_details = "Diverted via TProxy on port " + CORE_TPROXY_INBOUND_PORT + " with firewall mark " + NFT_FAKEIP_MARK + ".";
    }

    let stage5 = {
        stage: 5,
        name: "nftables_interception",
        table: NFT_TABLE_NAME,
        chain: client_info.is_router ? "output" : "prerouting",
        hook: client_info.is_router ? "output (-100)" : "prerouting priority dstnat (-100)",
        intercepted: nft_intercepted,
        fwmark: nft_mark,
        action: nft_action,
        details: nft_details
    };

    // ─── Stage 6: Policy Routing Table ────────────────────────────────────────
    let rt_table = "main";
    let rt_rule = "lookup main priority 32766";
    let rt_route = "default via WAN gateway dev wan";
    let rt_details = "";

    if (nft_intercepted && (nft_mark == NFT_FAKEIP_MARK || nft_mark == "0x10000000")) {
        rt_table = RT_TABLE_NAME + " (100)";
        let ip_cmd = (target_info.type == "ipv6" && eff_v6.ipv6_active) ? "ip -6 rule" : "ip rule";
        rt_rule = ip_cmd + ": from all fwmark " + NFT_FAKEIP_MARK + "/" + NFT_FAKEIP_MARK + " lookup " + RT_TABLE_NAME + " priority 10000";
        rt_route = (target_info.type == "ipv6" && eff_v6.ipv6_active)
            ? ("local ::/0 dev lo table " + RT_TABLE_NAME)
            : ("local default dev lo table " + RT_TABLE_NAME);
        rt_details = (target_info.type == "ipv6" && eff_v6.effective == "tunnel_over_v4" && target_info.is_fakeip)
            ? "FakeIPv6 packet marked before @localv6 return, diverted to loopback via ip -6 rule, and carried by tachyon-core over IPv4 transport."
            : "Fwmark matches policy rule; packet diverted to loopback (dev lo) so local TProxy socket can accept it.";
    } else if (nft_mark == "drop") {
        rt_table = "none";
        rt_rule = "dropped in nftables";
        rt_route = "none (IPv6 leak-guard)";
        rt_details = "Packet terminated before routing by tachyon-ipv6-leak-guard.";
    } else {
        rt_table = "main";
        rt_rule = "from all lookup main priority 32766";
        rt_route = "default via WAN gateway";
        rt_details = "Standard Linux routing; packet forwarded directly over native interfaces.";
    }

    let stage6 = {
        stage: 6,
        name: "policy_routing",
        table: rt_table,
        ip_rule: rt_rule,
        route: rt_route,
        details: rt_details
    };

    // ─── Stage 7: Core Engine & Outbound Resolution ───────────────────────────
    let outbound_res = resolve_outbound_node(matched_section, action, uci_cfg);

    let stage7 = {
        stage: 7,
        name: "engine_outbound",
        engine: active_engine,
        engaged: !(is_direct_route || action == "dns" || action == "hosts"),
        inbound_tag: is_direct_route ? "none" : ((action == "dns" || action == "hosts") ? "dns-in" : proxy_inbound),
        group_tag: outbound_res.group_tag,
        group_type: outbound_res.group_type,
        selected_node: outbound_res.selected_node,
        node_type: outbound_res.node_type,
        server_address: outbound_res.server_address,
        server_port: outbound_res.server_port,
        transport: outbound_res.transport,
        details: is_direct_route
            ? "Core engine is bypassed entirely; unmarked packet is forwarded directly to WAN by the Linux kernel (0ms overhead)."
            : (action == "block"
                ? "Engine drops traffic via reject action."
                : (action == "dns"
                    ? "DNS queries are handled by '" + outbound_res.group_tag + "' (" + outbound_res.server_address + "); subsequent data connections go directly to the resolved IP via direct-out."
                    : (action == "hosts"
                        ? "DNS queries are answered from static hosts override; subsequent data connections go directly to the mapped IP via direct-out."
                        : "Engine routes packet to outbound group '" + outbound_res.group_tag + "', selecting node '" + outbound_res.selected_node + "' (" + outbound_res.node_type + " / " + outbound_res.transport + ").")))
    };

    // ─── Final Verdict & Explanations ─────────────────────────────────────────
    let verdict = "proxied";
    if (is_direct_route) verdict = "direct";
    else if (action == "block") verdict = "blocked";
    else if (action == "dns") verdict = "dns";
    else if (action == "hosts") verdict = "hosts";

    let rule_desc = matched_rule ? (matched_rule.rule_type + " '" + matched_rule.rule_value + "'") : "default rule";
    let client_str = client_info.raw || client_info.ip;

    let en_msg = "";
    let ru_msg = "";

    if (verdict == "proxied") {
        en_msg = "Traffic from " + client_str + " to " + target_info.host + ":" + port + " matches section '" + section_name + "' (" + rule_desc + "). Diverted via TProxy (" + NFT_FAKEIP_MARK + ") to " + active_engine + ". Routed to outbound group '" + outbound_res.group_tag + "', active node '" + outbound_res.selected_node + "' (" + outbound_res.node_type + ").";
        ru_msg = "Трафик от " + client_str + " к " + target_info.host + ":" + port + " совпадает с секцией «" + (section_label || section_name) + "» (" + rule_desc + "). Перехвачен через TProxy (" + NFT_FAKEIP_MARK + ") в " + active_engine + ". Направлен в группу «" + outbound_res.group_tag + "», активный узел: «" + outbound_res.selected_node + "» (" + outbound_res.node_type + ").";
    } else if (verdict == "direct") {
        en_msg = "Traffic from " + client_str + " to " + target_info.host + ":" + port + " is routed DIRECTLY to WAN by the Linux kernel without entering " + active_engine + " (matched: " + (section_name ? ("section '" + section_name + "'") : "default direct") + ").";
        ru_msg = "Трафик от " + client_str + " к " + target_info.host + ":" + port + " направляется НАПРЯМУЮ в WAN ядром Linux в обход " + active_engine + " (правило: " + (section_name ? ("секция «" + (section_label || section_name) + "»") : "прямой маршрут по умолчанию") + ").";
    } else if (verdict == "dns") {
        en_msg = "Domain " + target_info.host + " matches DNS section '" + section_name + "' (" + rule_desc + "). DNS queries are routed to custom server '" + outbound_res.group_tag + "' (" + outbound_res.server_address + "), while subsequent data traffic to the resolved IP goes DIRECTLY to WAN (direct-out).";
        ru_msg = "Домен " + target_info.host + " совпадает с DNS-секцией «" + (section_label || section_name) + "» (" + rule_desc + "). DNS-запросы направляются на кастомный сервер «" + outbound_res.group_tag + "» (" + outbound_res.server_address + "), а последующий трафик к полученному IP-адресу идёт НАПРЯМУЮ в WAN (direct-out).";
    } else if (verdict == "hosts") {
        en_msg = "Domain " + target_info.host + " matches static hosts section '" + section_name + "' (" + rule_desc + "). DNS resolves to the configured static IP, and traffic to that IP goes DIRECTLY to WAN (direct-out).";
        ru_msg = "Домен " + target_info.host + " совпадает с секцией статических хостов «" + (section_label || section_name) + "» (" + rule_desc + "). DNS возвращает заданный статический IP, а трафик к нему идёт НАПРЯМУЮ в WAN (direct-out).";
    } else if (verdict == "blocked") {
        en_msg = "Traffic from " + client_str + " to " + target_info.host + ":" + port + " is BLOCKED by section '" + section_name + "' (" + rule_desc + ").";
        ru_msg = "Трафик от " + client_str + " к " + target_info.host + ":" + port + " ЗАБЛОКИРОВАН секцией «" + (section_label || section_name) + "» (" + rule_desc + ").";
    }

    if (length(excluded_matches) > 0) {
        let en_notes = [];
        let ru_notes = [];
        for (let em in excluded_matches) {
            push(en_notes, "Excluded from section '" + em.section + "' (" + em.matched_rule_type + " '" + em.matched_rule_value + "') due to excluded_domains ('" + em.excluded_by + "').");
            push(ru_notes, "Исключено из секции «" + (em.section_label || em.section) + "» (" + em.matched_rule_type + " «" + em.matched_rule_value + "») правилом excluded_domains («" + em.excluded_by + "»).");
        }
        en_msg += " " + join(" ", en_notes);
        ru_msg += " " + join(" ", ru_notes);
    }

    let report_obj = {
        success: true,
        query: {
            client: client_str,
            client_mac: client_info.mac,
            target: target_info.host,
            target_type: target_info.type,
            port: port,
            proto: proto
        },
        verdict: verdict,
        matched_section: section_name,
        matched_rule: {
            type: matched_rule ? matched_rule.rule_type : "default_fallback",
            value: matched_rule ? matched_rule.rule_value : "none",
            section: section_name || "default",
            action: action
        },
        stages: {
            "1_client_classification": stage1,
            "2_target_classification": stage2,
            "3_section_matching": stage3,
            "4_dns_decision": stage4,
            "5_nftables_interception": stage5,
            "6_policy_routing": stage6,
            "7_engine_outbound": stage7
        },
        explanation: {
            en: en_msg,
            ru: ru_msg
        }
    };
    if (length(excluded_matches) > 0)
        report_obj.excluded_sections = excluded_matches;
    if (length(quarantined_matches) > 0)
        report_obj.quarantined_sections = quarantined_matches;
    return report_obj;
}

// ─── Formatters & CLI Presentation ────────────────────────────────────────────

function format_text_report(report) {
    if (!report.success) {
        return "Route Explain Error: " + (report.error || "Unknown error") + "\n";
    }

    let q = report.query;
    let lines = [];
    push(lines, "══════════════════════════════════════════════════════════════════════════════");
    push(lines, "                    TACHYON ROUTE DECISION EXPLAINER                         ");
    push(lines, "══════════════════════════════════════════════════════════════════════════════");
    push(lines, sprintf(" Query:   Client %s -> Target %s:%d (%s)", q.client, q.target, q.port, q.proto));
    push(lines, sprintf(" Verdict: [%s] (Rule: %s:%s -> action '%s')",
        uc(report.verdict),
        report.matched_rule.type,
        report.matched_rule.value,
        report.matched_rule.action
    ));
    push(lines, "──────────────────────────────────────────────────────────────────────────────");
    push(lines, " Pipeline Journey:");

    let s1 = report.stages["1_client_classification"];
    push(lines, sprintf("  1. Client:      %s (%s) [Excluded: %s]", s1.client, s1.client_type, s1.is_excluded ? "YES" : "NO"));

    let s2 = report.stages["2_target_classification"];
    push(lines, sprintf("  2. Target:      %s (type: %s, private: %s)", s2.target, s2.target_type, s2.is_private_ip ? "YES" : "NO"));

    let s3 = report.stages["3_section_matching"];
    push(lines, sprintf("  3. Section:     %s (action: %s, rule: %s='%s')",
        s3.matched_section || "(none)", s3.action, s3.rule_type, s3.rule_value));
    if (type(s3.excluded_sections) == "array" && length(s3.excluded_sections) > 0) {
        let ex_labels = [];
        for (let em in s3.excluded_sections)
            push(ex_labels, em.section + " (" + em.excluded_by + ")");
        push(lines, sprintf("     Excluded:    %s", join(", ", ex_labels)));
    }
    if (type(s3.quarantined_sections) == "array" && length(s3.quarantined_sections) > 0) {
        let q_labels = [];
        for (let qm in s3.quarantined_sections)
            push(q_labels, qm.section + " (" + qm.reason + ")");
        push(lines, sprintf("     Quarantined: %s skipped", join(", ", q_labels)));
    }

    let s4 = report.stages["4_dns_decision"];
    push(lines, sprintf("  4. DNS Mode:    %s (resolver: %s)", s4.mode, s4.resolver));

    let s5 = report.stages["5_nftables_interception"];
    push(lines, sprintf("  5. nftables:    Intercepted=%s (table: %s, mark: %s, action: %s)",
        s5.intercepted ? "YES" : "NO", s5.table, s5.fwmark, s5.action));

    let s6 = report.stages["6_policy_routing"];
    push(lines, sprintf("  6. Routing:     Table '%s' (%s)", s6.table, s6.route));

    let s7 = report.stages["7_engine_outbound"];
    if (s7.engaged == false && (report.verdict == "direct" || report.verdict == "local")) {
        push(lines, sprintf("  7. Engine:      Bypassed (%s not entered) -> %s (%s)",
            s7.engine, s7.selected_node, s7.node_type));
    } else {
        push(lines, sprintf("  7. Engine:      %s -> Outbound Group '%s' -> Node '%s' (%s)",
            s7.engine, s7.group_tag, s7.selected_node, s7.node_type));
    }

    push(lines, "──────────────────────────────────────────────────────────────────────────────");
    push(lines, " Explanation (RU):");
    push(lines, "  " + report.explanation.ru);
    push(lines, " Explanation (EN):");
    push(lines, "  " + report.explanation.en);
    push(lines, "══════════════════════════════════════════════════════════════════════════════");

    return join("\n", lines) + "\n";
}

// ─── Self-Test ────────────────────────────────────────────────────────────────

function selftest() {
    let passed = 0;
    let failed = 0;

    function assert(cond, name) {
        if (cond) {
            passed++;
        } else {
            failed++;
            warn("FAIL: " + name + "\n");
        }
    }

    // Test 1: IPv4 CIDR matching
    assert(ipv4_in_cidr("192.168.1.50", "192.168.1.0/24") == true, "ipv4 in /24 subnet");
    assert(ipv4_in_cidr("192.168.2.1", "192.168.1.0/24") == false, "ipv4 not in /24 subnet");
    assert(ipv4_in_cidr("10.5.20.1", "10.0.0.0/8") == true, "ipv4 in /8 subnet");
    assert(ipv4_in_cidr("198.18.5.12", "198.18.0.0/15") == true, "fakeip in /15 subnet");

    // Test 2: Private IP detection
    assert(is_private_ipv4("127.0.0.1") == true, "loopback is private");
    assert(is_private_ipv4("192.168.1.1") == true, "192.168.1.1 is private");
    assert(is_private_ipv4("10.0.0.1") == true, "10.0.0.1 is private");
    assert(is_private_ipv4("8.8.8.8") == false, "8.8.8.8 is public");
    assert(is_private_ipv4("1.1.1.1") == false, "1.1.1.1 is public");

    // Test 3: Domain matching
    assert(domain_matches_exact("instagram.com", "instagram.com") == true, "domain exact match");
    assert(domain_matches_exact("api.instagram.com", "instagram.com") == false, "domain exact mismatch");
    assert(domain_matches_suffix("api.instagram.com", "instagram.com") == true, "domain suffix match");
    assert(domain_matches_suffix("fakeinstagram.com", "instagram.com") == false, "domain suffix boundary check");
    assert(domain_matches_suffix("instagram.com", ".instagram.com") == true, "leading dot suffix");
    assert(domain_matches_keyword("my-instagram-app.com", "instagram") == true, "domain keyword match");

    // Test 4: Community matching
    assert(check_community_domain_match("t.me", "telegram") == true, "community telegram t.me");
    assert(check_community_domain_match("discord.gg", "discord") == true, "community discord discord.gg");
    assert(check_community_domain_match("instagram.com", "meta") == true, "community meta instagram.com");
    assert(check_community_domain_match("gemini.google.com", "google_ai") == true, "community google_ai gemini.google.com");
    assert(check_community_domain_match("doubleclick.net", "ads_hagezi_pro") == true, "community ads_hagezi_pro doubleclick.net");
    assert(check_community_domain_match("ya.ru", "russia_outside") == true, "community russia_outside ya.ru");

    // Test 5: Target normalization
    let norm1 = normalize_target_input("https://instagram.com:8443/feed");
    assert(norm1.host == "instagram.com" && norm1.port == 8443, "normalize target URL with port");

    let norm2 = normalize_target_input("*.youtube.com.");
    assert(norm2.host == "youtube.com", "normalize wildcard and trailing dot");

    // Test 6: Route explanation for local IP
    let res_local = explain_route("192.168.1.100", "192.168.1.1", 80, "tcp");
    assert(res_local.success == true && res_local.verdict == "local", "local IP verdict is 'local'");
    assert(res_local.stages["5_nftables_interception"].intercepted == false, "local IP not intercepted in nftables");

    // Test 7: Route explanation for external domain with mock config
    let res_dom = explain_route("192.168.1.55", "instagram.com", 443, "tcp");
    assert(res_dom.success == true, "explain_route succeeds for domain");
    assert(res_dom.query.target == "instagram.com", "query target recorded");
    assert(res_dom.stages["1_client_classification"].stage == 1, "stage 1 exists");
    assert(res_dom.stages["7_engine_outbound"].stage == 7, "stage 7 exists");

    // Test 8: Formatter produces expected output
    let text = format_text_report(res_dom);
    assert(index(text, "TACHYON ROUTE DECISION EXPLAINER") >= 0, "text formatter header");
    assert(index(text, "instagram.com") >= 0, "text formatter includes target");

    // Test 9: GeoIP country target detection
    assert(target_matches_country({ host: "yandex.ru" }, "ru", true, false) == true, "yandex.ru matches ru country");
    assert(target_matches_country({ host: "kinopoisk.ru" }, "ru", true, false) == true, "kinopoisk.ru matches ru country");
    assert(target_matches_country({ host: "4pda.to" }, "ru", true, false) == false, "4pda.to does not match ru country");
    assert(target_matches_country({ host: "1.1.1.1" }, "ru", false, true) == false, "1.1.1.1 does not match ru country");

    // Test 10: Section match with GeoIP exclusion (Issue #179)
    let sec_main = {
        ".name": "sec_main",
        enabled: "1",
        action: "connection",
        geoip_country: [ "ru" ],
        geoip_mode: "exclude"
    };
    let dummy_client = { ip: "192.168.1.100", mac: null, is_router: false, is_excluded: false };

    let m_4pda = evaluate_section_match(sec_main, dummy_client, { host: "4pda.to", type: "domain" }, 443, "tcp");
    assert(m_4pda != null, "4pda.to matches geoip exclude section");
    assert(m_4pda.rule_type == "geoip_exclude", "4pda rule type is geoip_exclude");
    assert(m_4pda.rule_value == "!ru", "4pda rule value is !ru");

    let m_yandex = evaluate_section_match(sec_main, dummy_client, { host: "yandex.ru", type: "domain" }, 443, "tcp");
    assert(m_yandex == null, "yandex.ru is excluded from geoip exclude section");

    let m_all = evaluate_section_match({ enabled: "1", match_all: "1" }, dummy_client, { host: "example.org", type: "domain" }, 443, "tcp");
    assert(m_all != null && m_all.rule_type == "match_all", "match_all rule matches");

    // Test 11: Standalone port + protocol condition matching (UDP 7600, 7777 -> Direct)
    let sec_udp_ports = {
        ".name": "Direct",
        enabled: "1",
        action: "bypass",
        ports: [ "7600", "7777" ],
        protocol: [ "udp" ]
    };
    let m_udp_7600 = evaluate_section_match(sec_udp_ports, dummy_client, { host: "34.6.146.185", type: "ipv4" }, 7600, "udp");
    assert(m_udp_7600 != null && m_udp_7600.rule_type == "protocol_port" && m_udp_7600.rule_value == "udp:7600", "UDP 7600 matches port+protocol section");
    let m_tcp_7600 = evaluate_section_match(sec_udp_ports, dummy_client, { host: "34.6.146.185", type: "ipv4" }, 7600, "tcp");
    assert(m_tcp_7600 == null, "TCP 7600 does not match UDP-only port+protocol section");
    let m_udp_443 = evaluate_section_match(sec_udp_ports, dummy_client, { host: "34.6.146.185", type: "ipv4" }, 443, "udp");
    assert(m_udp_443 == null, "UDP 443 does not match 7600/7777 port+protocol section");

    // Test 12: WireGuard endpoint resolution in sb_cfg.endpoints without cross-section fallback
    let wg_sec = { ".name": "AWG_HL", enabled: "1", action: "connection" };
    let wg_res = resolve_outbound_node(wg_sec, "connection", {
        _clash_proxies: {},
        _sb_cfg: {
            outbounds: [
                { type: "desync", tag: "YTB-desync-out", mode: "disorder" },
                { type: "selector", tag: "AWG_HL-out", outbounds: [ "AWG_HL-1-out" ], "default": "AWG_HL-1-out" }
            ],
            endpoints: [
                {
                    type: "wireguard",
                    tag: "AWG_HL-1-out",
                    jc: 4,
                    peers: [ { address: "198.51.100.10", port: 51820 } ]
                }
            ]
        }
    });
    assert(wg_res.group_tag == "AWG_HL-out", "WireGuard endpoint group_tag is AWG_HL-out");
    assert(wg_res.selected_node == "AWG_HL-1-out", "WireGuard endpoint selected_node is AWG_HL-1-out (not YTB-desync-out)");
    assert(wg_res.node_type == "wireguard", "WireGuard endpoint node_type is wireguard");
    assert(wg_res.server_address == "198.51.100.10" && wg_res.server_port == 51820, "WireGuard peer address and port extracted");

    let missing_res = resolve_outbound_node(wg_sec, "connection", {
        _clash_proxies: {},
        _sb_cfg: {
            outbounds: [
                { type: "desync", tag: "YTB-desync-out", mode: "disorder" },
                { type: "selector", tag: "AWG_HL-out", outbounds: [ "AWG_HL-missing-out" ], "default": "AWG_HL-missing-out" }
            ],
            endpoints: []
        }
    });
    assert(missing_res.node_type == "unresolved" && missing_res.selected_node == "AWG_HL-missing-out", "Missing node reports unresolved instead of picking foreign section YTB-desync-out");

    // Test 13 (#469): Quarantined / unsupported-action sections (including action='direct') are skipped cleanly
    let q_uci_cfg = {
        settings: { engine: "tachyon-core" },
        sections: [
            { ".name": "bad_direct", ".type": "section", enabled: "1", action: "direct", domain: [ "quarantine.example" ] },
            { ".name": "good_proxy", ".type": "section", enabled: "1", action: "proxy", domain: [ "quarantine.example" ] },
            { ".name": "val_quarantined", ".type": "section", enabled: "1", action: "bypass", domain: [ "qfile.example" ] }
        ],
        conditions: {},
        outbound_sources: {},
        outbound_groups: {},
        balancers: {},
        nodes: [],
        dns_hosts: []
    };
    let res_direct_skip = explain_route("192.168.1.55", "quarantine.example", 443, "tcp", {
        uci_cfg: q_uci_cfg,
        quarantined_sections: {}
    });
    assert(res_direct_skip.verdict == "proxied" && res_direct_skip.matched_section == "good_proxy", "Section with unsupported action='direct' is skipped instead of returning DIRECT");
    assert(type(res_direct_skip.quarantined_sections) == "array" && length(res_direct_skip.quarantined_sections) == 1 && res_direct_skip.quarantined_sections[0].section == "bad_direct", "Skipped unsupported-action section is reported in quarantined_sections");
    assert(index(format_text_report(res_direct_skip), "Quarantined: bad_direct") >= 0, "Text report lists skipped quarantined section");

    let res_qfile_skip = explain_route("192.168.1.55", "qfile.example", 443, "tcp", {
        uci_cfg: q_uci_cfg,
        quarantined_sections: { val_quarantined: "invalid TLS settings" }
    });
    assert(res_qfile_skip.verdict == "direct" && res_qfile_skip.matched_rule.type == "default_fallback", "Quarantined section falls through to default fallback");
    assert(type(res_qfile_skip.quarantined_sections) == "array" && res_qfile_skip.quarantined_sections[0].section == "val_quarantined", "Quarantined section recorded in fallback case");

    let res_unmatched = explain_route("192.168.1.55", "unmatched-fallback.example", 443, "tcp", {
        uci_cfg: q_uci_cfg,
        quarantined_sections: {}
    });
    assert(res_unmatched.verdict == "direct" && res_unmatched.matched_rule.type == "default_fallback", "Unmatched domain still uses default fallback verdict 'direct'");

    print(sprintf("Route explain selftest: %d passed, %d failed\n", passed, failed));
    return failed == 0 ? 0 : 1;
}

// ─── Module Exports & CLI Handling ────────────────────────────────────────────

if ((sourcepath(1) == null || sourcepath(1) == "") && length(ARGV) > 0) {
    let mode = ARGV[0] || "";

    if (mode == "selftest") {
        exit(selftest());
    } else if (mode == "explain") {
        let client = ARGV[1] || "";
        let target = ARGV[2] || "";
        let port = ARGV[3] || 0;
        let proto = ARGV[4] || "tcp";
        if (target == "" && client != "" && substr(client, 0, 2) != "--") {
            target = client;
            client = "";
        }
        let format = "text";

        // Check for --format flag in any argument position
        for (let i = 1; i < length(ARGV); i++) {
            if (ARGV[i] == "--format" && i + 1 < length(ARGV)) {
                format = ARGV[i + 1];
            } else if (ARGV[i] == "--json") {
                format = "json";
            }
        }

        let report = explain_route(client, target, port, proto);
        if (format == "json") {
            print(sprintf("%J\n", report));
        } else {
            print(format_text_report(report));
        }
        exit(report.success ? 0 : 1);
    }
}

return {
    explain_route,
    format_text_report,
    normalize_target_input,
    classify_client,
    ipv4_in_cidr,
    is_private_ip,
    domain_matches_exact,
    domain_matches_suffix,
    domain_matches_keyword,
    domain_matches_regex,
    check_community_domain_match,
    check_community_ip_match,
    target_matches_country,
    evaluate_section_match,
    resolve_outbound_node,
    selftest
};
