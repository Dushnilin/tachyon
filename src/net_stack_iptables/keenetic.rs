//! Integrate with NDM-owned chains without changing or copying their rules.
use super::*;
use crate::keenetic_policy::{self, Scope, VerifiedRules};
use anyhow::{Result, ensure};
use sha2::{Digest, Sha256};

const PRE: &str = "-A PREROUTING -j TACHYON_PREROUTING";
const DIVERT: &str = "-A PREROUTING -p tcp -m socket -j TACHYON_DIVERT";
const DNS: &str = "-A PREROUTING -j TACHYON_DNS_NAT";

fn anchor(v6: bool) -> &'static str {
    if v6 {
        "_NDM_HOTSPOT_PRERT"
    } else {
        "_NDM_HOTSPOT_PREROUTING_MANGL"
    }
}

fn prerouting(rules: &str) -> impl Iterator<Item = &str> {
    rules.lines().filter(|l| l.starts_with("-A PREROUTING "))
}

// The classifier remains installed even when no clients have a policy.
// Accept an empty chain, but never accept half of a MARK/CONNMARK pair.
fn classifier(mangle: &str, v6: bool) -> Result<(usize, std::collections::BTreeSet<u32>)> {
    let name = anchor(v6);
    let jump = format!("-A PREROUTING -j {name}");
    let mut list = prerouting(mangle)
        .filter(|l| *l != DIVERT && *l != PRE)
        .enumerate()
        .filter(|(_, l)| *l == jump);
    let Some((index, _)) = list.next() else {
        anyhow::bail!("Missing NDM classifier {name}");
    };
    ensure!(list.next().is_none(), "Ambiguous NDM classifier {name}");
    let mut marks = std::collections::BTreeSet::new();
    let prefix = format!("-A {name} ");
    let mut previous = None;
    for rule in mangle.lines().filter_map(|l| l.strip_prefix(&prefix)) {
        if let Some((selector, mark)) = previous.take() {
            ensure!(
                matches!(
                    rule.strip_prefix(selector),
                    Some(
                        "-j CONNMARK --save-mark"
                            | "-j CONNMARK --save-mark --nfmask 0xffffffff --ctmask 0xffffffff"
                    )
                ),
                "NDM classifier {name} does not save full policy marks"
            );
            if mark != 0 {
                marks.insert(mark);
            }
            continue;
        }
        if let Some((selector, value)) = rule
            .split_once("-j MARK --set-xmark ")
            .or_else(|| rule.split_once("-j MARK --set-mark "))
            && let Some(hex) = value
                .strip_suffix("/0xffffffff")
                .unwrap_or(value)
                .strip_prefix("0x")
            && let Ok(mark) = u32::from_str_radix(hex, 16)
        {
            previous = Some((selector, mark));
        } else {
            ensure!(
                !rule.contains("-j MARK ") && !rule.contains("-j CONNMARK --save-mark"),
                "Incomplete NDM classifier {name}"
            );
        }
    }
    ensure!(
        previous.is_none()
            && (!marks.is_empty() || mangle.lines().any(|l| l == format!("-N {name}"))),
        "Incomplete NDM classifier {name}"
    );
    Ok((index + 2, marks))
}

pub(super) fn ordered(mangle: &str, v6: bool) -> bool {
    let jump = format!("-A PREROUTING -j {}", anchor(v6));
    let hooks: Vec<_> = prerouting(mangle).collect();
    let loopback_only = hooks.first() == Some(&PRE)
        && mangle
            .lines()
            .any(|l| l.starts_with("-A TACHYON_PREROUTING -i lo "))
        && mangle
            .lines()
            .any(|l| l == "-A TACHYON_PREROUTING -j RETURN")
        && !mangle.lines().any(|l| {
            l.starts_with("-A TACHYON_PREROUTING ")
                && l.ends_with("-j TACHYON_TPROXY")
                && !l.starts_with("-A TACHYON_PREROUTING -i lo ")
        });
    (loopback_only || hooks.windows(2).any(|p| p == [&jump, PRE]))
        && hooks.iter().filter(|&&l| l == PRE).count() == 1
        && !hooks.contains(&DIVERT)
}

// Only a resolved, empty binding set allows an absent NDM classifier. An
// unresolved selection still requires a fully operational classifier.
fn empty_selection(store: &RouterStoreData) -> bool {
    store.settings.selected_policies()
        && store
            .settings
            .keenetic_scope
            .as_ref()
            .is_some_and(|s| s.bindings.is_empty())
}

async fn listing(bin: &str, table: &str) -> Result<String> {
    run_iptables_output(bin, &["-t", table, "-S"])
        .await
        .map_err(anyhow::Error::msg)
}

// Emit exact deletions and insertion in the SAME COMMIT as the new rules.
// Never delete by number: a racing firmware reload must not delete an NDM rule.
fn move_hooks(section: &mut String, live: &str, v6: bool, selected: bool, nat: bool) -> Result<()> {
    let owned = if nat { &[DNS][..] } else { &[PRE, DIVERT][..] };
    let mut changes = String::new();
    for line in prerouting(live).filter(|l| owned.contains(l)) {
        let _ = writeln!(changes, "-D{}", &line[2..]);
    }
    let pos = if selected && !nat {
        classifier(live, v6)?.0
    } else {
        1
    };
    let jump = if nat { DNS } else { PRE };
    let _ = writeln!(
        changes,
        "-I PREROUTING {pos}{}",
        &jump["-A PREROUTING".len()..]
    );
    ensure!(
        section.contains("\nCOMMIT"),
        "Invalid iptables restore section"
    );
    *section = section.replacen("\nCOMMIT", &format!("\n{changes}COMMIT"), 1);
    Ok(())
}

// Keep the first hook's position relative to firmware rules. Recreate only
// missing or duplicated unconditional jumps, in the same commit as the chains.
fn prepare_filter_hooks(rules: &mut String, live: &str) -> Result<()> {
    let start = rules
        .find("*filter\n")
        .ok_or_else(|| anyhow::anyhow!("Missing filter table"))?;
    let end = rules[start..]
        .find("\nCOMMIT")
        .ok_or_else(|| anyhow::anyhow!("Missing filter commit"))?;
    let mut changes = String::new();
    for (chain, guard) in GUARD_HOOKS {
        let prefix = format!("-A {chain} ");
        let jump = format!("-A {chain} -j TACHYON_{chain}");
        let mut hooks = live
            .lines()
            .filter(|l| l.starts_with(&prefix))
            .enumerate()
            .filter(|(_, l)| *l == jump);
        let position = if let Some((index, _)) = hooks.next() {
            let duplicates = hooks.count();
            if duplicates == 0 {
                continue;
            }
            for _ in 0..=duplicates {
                writeln!(changes, "-D {chain} -j TACHYON_{chain}")?;
            }
            index + 1
        } else {
            let guard_hook = format!("-A {chain} -j {guard}");
            1 + usize::from(live.lines().any(|l| l == guard_hook))
        };
        writeln!(changes, "-I {chain} {position} -j TACHYON_{chain}")?;
    }
    if !changes.is_empty() {
        rules.insert_str(start + end + 1, &changes);
    }
    Ok(())
}

pub(super) async fn prepare_filter(bin: &str, rules: &mut String) -> Result<()> {
    prepare_filter_hooks(rules, &listing(bin, "filter").await?)
}

pub(super) async fn prepare_hooks(
    store: &RouterStoreData,
    bin: &str,
    v6: bool,
    redirect: bool,
    rules: &mut String,
) -> Result<()> {
    if !crate::platform::is_keenetic() || store.settings.proxy_mode != "tproxy" {
        return Ok(());
    }
    let selected = store.settings.selected_policies();
    let was_selected = event_path("enabled").exists();
    let live = match listing(bin, "mangle").await {
        Err(_) if !selected && !was_selected => return Ok(()),
        result => result?,
    };
    if selected
        || was_selected
        || live
            .lines()
            .any(|l| l.starts_with("-A TACHYON_PREROUTING ") && l.contains("-m connmark "))
        || ordered(&live, v6)
    {
        move_hooks(rules, &live, v6, selected && !empty_selection(store), false)?;
    }
    if selected && redirect && !store.settings.dont_touch_dhcp {
        let nat = listing(bin, "nat").await?;
        let start = rules
            .find("*nat\n")
            .ok_or_else(|| anyhow::anyhow!("Missing DNS rules"))?;
        let mut tail = rules.split_off(start);
        move_hooks(&mut tail, &nat, v6, true, true)?;
        rules.push_str(&tail);
    }
    if selected {
        prepare_filter(bin, rules).await?;
    }
    Ok(())
}

fn matches_available(raw: &str, intercept: bool) -> bool {
    ["connmark", "conntrack", "mac"]
        .iter()
        .all(|m| proc_table_contains_token(raw, m))
        && (!intercept
            || ["mark", "addrtype"]
                .iter()
                .all(|m| proc_table_contains_token(raw, m)))
}

// Preflight can run before the first TProxy apply, e.g. when leaving SOCKS.
async fn load_policy_modules() {
    for module in [
        "xt_mark",
        "xt_connmark",
        "xt_conntrack",
        "xt_mac",
        "xt_addrtype",
        "xt_TPROXY",
        "ipt_REDIRECT",
        "xt_REDIRECT",
    ] {
        try_modprobe_quiet(module).await;
    }
}

pub(crate) async fn validate_policy_kernel(store: &RouterStoreData) -> Result<()> {
    load_policy_modules().await;
    check_kernel(store, None, Check::Preflight)
        .await
        .map(|_| ())
}

// Compare the actual dispatch rules after a firmware reload. An intact jump
// to an empty (or stale) Tachyon chain is not a successful installation.
fn verify_dispatch(
    live: &str,
    store: &RouterStoreData,
    chain: &str,
    target: &str,
    v6: bool,
) -> Result<()> {
    let mut desired = String::new();
    let packet = chain == "TACHYON_PREROUTING";
    if chain == "TACHYON_FORWARD" {
        append_direct_exclusions(&mut desired, chain, store, v6);
    }
    append_policy_dispatch(&mut desired, store, chain, target, packet);
    let prefix = format!("-A {chain} ");
    // The policy gate is always the tail of the entry chain. In particular,
    // access restrictions must precede the jumps, not just exist somewhere.
    let actual = chain_rules(live, &prefix).collect::<Vec<_>>();
    let expected = chain_rules(&desired, &prefix).collect::<Vec<_>>();
    let jump = format!("-j {target}");
    let reentry = format!("-i lo -m mark --mark {ROUTER_TPROXY_FWMARK_MASKED} {jump}");
    let before = actual.strip_suffix(expected.as_slice());
    ensure!(
        before.is_some_and(|rules| if packet {
            rules == [reentry]
        } else {
            rules
                .iter()
                .all(|l| l != "-j RETURN" && !l.ends_with(&jump))
        }),
        "Keenetic policy dispatch changed in {chain}"
    );
    Ok(())
}

// iptables -S spells out the transport match, masks host bits and may omit a /0 source.
fn normalized_rule(rule: &str) -> String {
    let rule = rule.replace(" -m udp ", " ").replace(" -m tcp ", " ");
    if let Some((src, rest)) = rule.strip_prefix("-s ").and_then(|s| s.split_once(' '))
        && let Some(net) = crate::store::mask_cidr(src)
    {
        if net.ends_with("/0") {
            return rest.to_owned();
        }
        return format!("-s {net} {rest}");
    }
    rule
}

// Keep ordering: a LAN redirect shadows later sources.
fn dns_redirects(rules: &str) -> impl Iterator<Item = String> + '_ {
    rules.lines().filter_map(|line| {
        let rule = line.strip_prefix("-A TACHYON_POLICY_DNS ")?;
        if !rule.contains(" -j REDIRECT ") {
            return None;
        }
        Some(normalized_rule(rule))
    })
}

fn verify_dns_targets(nat: &str, store: &RouterStoreData, v6: bool, dual: bool) -> Result<()> {
    let mut desired = String::new();
    append_dns_redirects(
        &mut desired,
        "TACHYON_POLICY_DNS",
        store,
        &collect_managed_lan_ifaces(store),
        v6,
        dual,
        effective_entware_dns_port(store),
    );
    ensure!(
        dns_redirects(nat).eq(dns_redirects(&desired)),
        "Missing or out-of-date Keenetic DNS redirects"
    );
    Ok(())
}

fn verify_leak_guard(filter: &str) -> Result<()> {
    let first = filter
        .lines()
        .find(|l| l.starts_with("-A TACHYON_POLICY_FWD "));
    ensure!(
        first.is_some_and(|l| l == "-A TACHYON_POLICY_FWD -j DROP"
            || l == "-A TACHYON_POLICY_FWD -j REJECT"
            || l.starts_with("-A TACHYON_POLICY_FWD -j REJECT --reject-with ")),
        "Missing selected IPv6 leak guard"
    );
    Ok(())
}

// NDM can flush another table between commits. Before learning the first
// fingerprint, match the ordered protocols and targets of every chain we
// rebuilt. -S adds implicit match modules, masks and REJECT options, so its
// raw text cannot be compared to the restore script.
fn verify_install(script: &str, table: &str, live: &str) -> Result<()> {
    type Chains<'a> = std::collections::BTreeMap<&'a str, Vec<(&'a str, &'a str)>>;
    fn chains<'a>(lines: impl Iterator<Item = &'a str>) -> Chains<'a> {
        let mut chains = Chains::new();
        for line in lines {
            let Some((op, rest)) = line.split_once(' ') else {
                continue;
            };
            let (name, args) = rest.split_once(' ').unwrap_or((rest, ""));
            if !name.starts_with("TACHYON_") {
                continue;
            }
            match op {
                "-N" | "-F" => {
                    chains.entry(name).or_default();
                }
                "-A" => {
                    let value = |key: &str| {
                        args.split_ascii_whitespace()
                            .skip_while(|&a| a != key)
                            .nth(1)
                            .unwrap_or("")
                    };
                    let proto = match value("-p") {
                        "icmpv6" => "ipv6-icmp",
                        p => p,
                    };
                    chains.entry(name).or_default().push((proto, value("-j")));
                }
                _ => {}
            }
        }
        chains
    }
    let mut lines = script.lines();
    ensure!(
        lines.any(|l| l.strip_prefix('*') == Some(table)),
        "Missing {table} restore plan"
    );
    let actual = chains(live.lines());
    for (name, rules) in chains(lines.take_while(|l| *l != "COMMIT")) {
        ensure!(
            actual.get(name) == Some(&rules),
            "Incomplete Keenetic {table} chain {name}"
        );
    }
    Ok(())
}

enum Check<'a> {
    Preflight,
    Installed(&'a RestoreScripts),
    Refresh,
}

impl Check<'_> {
    // Auto mode can change while the individual tables are being committed.
    // An IPv6 filter-only plan is distinct from both dual-stack and no IPv6.
    fn verify_ipv6(&self, inspect: bool, dual: bool) -> Result<()> {
        if let Self::Installed((_, v6)) = self {
            let planned = v6
                .as_ref()
                .map(|rules| rules.lines().any(|l| l == "*mangle"));
            ensure!(
                planned == inspect.then_some(dual),
                "Keenetic IPv6 mode changed during policy installation"
            );
        }
        Ok(())
    }

    fn record(&self, hash: &mut Sha256, v6: bool, table: &str, live: &str) -> Result<()> {
        if let Self::Installed((v4_rules, v6_rules)) = self {
            let script = if v6 {
                v6_rules
                    .as_deref()
                    .ok_or_else(|| anyhow::anyhow!("Missing IPv6 restore plan"))?
            } else {
                v4_rules
            };
            verify_install(script, table, live)?;
        }
        // Compare the kernel's own -S representation across refreshes. Do not
        // hash NDM assignments, counters or the independently managed guard.
        hash.update([u8::from(v6)]);
        hash.update(table);
        for line in live.lines() {
            if line.starts_with("-A TACHYON_") && !line.starts_with("-A TACHYON_KILLSWITCH") {
                hash.update(line);
                hash.update(b"\n");
            }
        }
        Ok(())
    }
}

fn ordered_dns(nat: &str) -> bool {
    let mut hooks = prerouting(nat);
    hooks.next() == Some(DNS) && !hooks.any(|l| l == DNS)
}

fn verify_filter_hooks(filter: &str) -> Result<()> {
    for (chain, _) in GUARD_HOOKS {
        let hook = format!("-A {chain} -j TACHYON_{chain}");
        ensure!(
            filter.lines().filter(|l| *l == hook).count() == 1,
            "Expected one Keenetic filter hook in {chain}"
        );
    }
    Ok(())
}

async fn check_kernel(
    store: &RouterStoreData,
    stale: Option<&Scope>,
    check: Check<'_>,
) -> Result<VerifiedRules> {
    let verify = !matches!(check, Check::Preflight);
    let mut hash = Sha256::new();
    let s = &store.settings;
    let state = crate::store::resolve_effective_ipv6_state(
        &store.settings,
        crate::store::detect_wan6_runtime_available(),
    );
    let dual = state.is_active();
    let guard = state.is_leak_guard()
        || crate::store::normalize_ipv6_mode(&store.settings.ipv6_mode) == "off";
    let inspect_ipv6 = dual || (guard && Path::new("/proc/net/ip6_tables_names").exists());
    check.verify_ipv6(inspect_ipv6, dual)?;
    for v6 in [false, true] {
        let stem = if v6 { "ip6" } else { "ip" };
        if v6 && !inspect_ipv6 {
            continue;
        }
        let (Some(bin), Some(_)) = select_iptables_pair(v6) else {
            anyhow::bail!(
                "{} {stem}tables",
                s.policy_text("Не найдены утилиты", "Missing tools for")
            )
        };
        let intercept = !v6 || dual;
        let raw = std::fs::read_to_string(format!("/proc/net/{stem}_tables_matches"))?;
        ensure!(
            matches_available(&raw, intercept),
            "{} {stem}tables",
            s.policy_text(
                "Не загружены модули для проверки меток и клиентов в",
                "Missing policy matches for"
            )
        );
        if intercept {
            let live = listing(&bin, "mangle").await?;
            if !empty_selection(store) {
                let (_, marks) = classifier(&live, v6).map_err(|e| {
                    if s.keenetic_ru() {
                        e.context(format!("Проверьте цепочку {} в {stem}tables. Keenetic не присваивает метки политик или не сохраняет их в conntrack.", anchor(v6)))
                    } else { e }
                })?;
                if let Some(scope) = stale {
                    ensure!(
                        scope.bindings.values().all(|mark| marks.contains(mark)),
                        "{} {stem}tables",
                        s.policy_text(
                            "Сохранённые метки политик не подтверждены в",
                            "Cached policy marks no longer confirmed by"
                        )
                    );
                }
            }
            if verify {
                ensure!(
                    ordered(&live, v6),
                    s.policy_text(
                        "Изменился порядок правил TProxy в Keenetic.",
                        "Keenetic TProxy hook order changed"
                    )
                );
                verify_dispatch(&live, store, "TACHYON_PREROUTING", "TACHYON_TPROXY", v6)?;
                check.record(&mut hash, v6, "mangle", &live)?;
            }
            let targets = std::fs::read_to_string(format!("/proc/net/{stem}_tables_targets"))?;
            ensure!(
                proc_table_contains_token(&targets, "TPROXY"),
                "{} TPROXY ({stem}tables)",
                s.policy_text("Недоступен модуль", "Missing target")
            );
            if !store.settings.dont_touch_dhcp {
                ensure!(
                    proc_table_contains_token(&targets, "REDIRECT"),
                    "{} REDIRECT ({stem}tables)",
                    s.policy_text("Недоступен модуль", "Missing target")
                );
                let nat = listing(&bin, "nat").await?;
                if verify {
                    ensure!(
                        ordered_dns(&nat),
                        s.policy_text(
                            "Изменился порядок правил DNS в Keenetic.",
                            "Keenetic DNS hook order changed"
                        )
                    );
                    verify_dispatch(&nat, store, "TACHYON_DNS_NAT", "TACHYON_POLICY_DNS", v6)?;
                    verify_dns_targets(&nat, store, v6, dual)?;
                    check.record(&mut hash, v6, "nat", &nat)?;
                }
            }
        }
        if verify {
            let filter = listing(&bin, "filter").await?;
            if !intercept {
                verify_leak_guard(&filter)?;
            }
            verify_filter_hooks(&filter)?;
            verify_dispatch(&filter, store, "TACHYON_FORWARD", "TACHYON_POLICY_FWD", v6)?;
            check.record(&mut hash, v6, "filter", &filter)?;
        }
    }
    Ok(VerifiedRules {
        fingerprint: hash.finalize().into(),
        ipv6_active: dual,
    })
}

fn event_path(suffix: &str) -> std::path::PathBuf {
    crate::platform::paths()
        .runtime_tmpfs_dir
        .join(format!("keenetic-policy.{suffix}"))
}

pub(crate) fn queue_policy_refresh() -> Result<()> {
    crate::crypto_gen::write_bytes_with_mode_if_changed(event_path("pending"), b"1\n", 0o600)?;
    Ok(())
}

pub(super) async fn finish_all(store: &RouterStoreData, ok: bool) -> Result<()> {
    if !crate::platform::is_keenetic() {
        return Ok(());
    }
    let s = &store.settings;
    if !ok {
        keenetic_policy::apply_failed().await;
        return Ok(());
    }
    let _ = std::fs::remove_file(event_path("enabled"));
    for v6 in [false, true] {
        let _ = std::fs::remove_file(guard_cleanup_path(v6));
    }
    let _ = std::fs::remove_file(event_path("pending"));
    keenetic_policy::applied(s, None).await
}

async fn install(store: &RouterStoreData) -> Result<()> {
    let plan = Box::pin(apply_resolved_iptables(store)).await?;
    let verified = check_kernel(store, None, Check::Installed(&plan)).await?;
    keenetic_policy::applied(&store.settings, Some(verified)).await
}

// Called with the existing iptables apply lock held. Each table commit is
// atomic, but the firmware can rebuild the other tables between commits.
pub(super) async fn apply_selected(store: &RouterStoreData) -> Result<()> {
    crate::crypto_gen::write_bytes_with_mode_if_changed(event_path("enabled"), b"1\n", 0o600)?;
    let (scope, stale) = keenetic_policy::runtime(&store.settings).await?;
    let mut out = Box::new(store.clone());
    out.settings.keenetic_scope = Some(scope);
    load_policy_modules().await;
    check_kernel(
        &out,
        if stale {
            out.settings.keenetic_scope.as_ref()
        } else {
            None
        },
        Check::Preflight,
    )
    .await?;
    let Err(err) = Box::pin(install(&out)).await else {
        return Ok(());
    };
    let Some(previous) = keenetic_policy::rollback_scope().await else {
        return Err(err);
    };
    let desired = out.settings.keenetic_scope.replace(previous);
    // rollback_scope already validated the marks against a fresh catalog.
    // A clientless policy has no corresponding MARK rule.
    if check_kernel(&out, None, Check::Preflight).await.is_err() {
        return Err(err);
    }
    let retry = Box::pin(install(&out)).await;
    retry_result(
        err,
        retry,
        desired.as_ref(),
        out.settings.keenetic_scope.as_ref(),
    )
}

// After an NDM reset the previous bindings can be exactly the requested
// ones. A verified retry must not trigger the failure kill switch.
fn retry_result(
    original: anyhow::Error,
    retry: Result<()>,
    desired: Option<&Scope>,
    restored: Option<&Scope>,
) -> Result<()> {
    if let Err(err) = retry {
        anyhow::bail!("{original:#}. Failed to restore previous policy bindings: {err:#}");
    }
    ensure!(
        desired.is_some() && desired == restored,
        "{original:#}. Previous validated policy bindings restored"
    );
    Ok(())
}

const GUARD_HOOKS: [(&str, &str); 2] = [
    ("FORWARD", "TACHYON_KILLSWITCH"),
    ("INPUT", "TACHYON_KILLSWITCH_IN"),
];

// Commit both hooks with their chains. Never use a failed -C as evidence
// that an insert is necessary, or delete an NDM rule by its position.
fn guard_transaction(live: &str, desired: Option<&str>) -> Result<String> {
    let mut rules = desired
        .unwrap_or("*filter\nCOMMIT\n")
        .strip_suffix("COMMIT\n")
        .ok_or_else(|| anyhow::anyhow!("Invalid kill switch section"))?
        .to_owned();
    for (chain, target) in GUARD_HOOKS {
        let jump = format!("-A {chain} -j {target}");
        for _ in live.lines().filter(|l| *l == jump) {
            writeln!(rules, "-D {chain} -j {target}")?;
        }
        if desired.is_some() {
            writeln!(rules, "-I {chain} 1 -j {target}")?;
        }
    }
    rules.push_str("COMMIT\n");
    Ok(rules)
}

fn chain_rules<'a>(rules: &'a str, prefix: &'a str) -> impl Iterator<Item = String> + 'a {
    rules.lines().filter_map(move |l| {
        let rule = l.strip_prefix(prefix)?;
        let mut rule = normalized_rule(rule).replace("/0xffffffff", "");
        if rule.starts_with("-m mac --mac-source ") {
            rule.make_ascii_lowercase();
        }
        Some(rule)
    })
}

fn verify_guard(live: &str, desired: Option<&str>) -> Result<()> {
    for (chain, target) in GUARD_HOOKS {
        let jump = format!("-A {chain} -j {target}");
        let count = live.lines().filter(|l| *l == jump).count();
        ensure!(
            count == usize::from(desired.is_some()),
            "Unexpected kill switch hook count in {chain}"
        );
        if let Some(rules) = desired {
            let prefix = format!("-A {chain} ");
            ensure!(
                live.lines().find(|l| l.starts_with(&prefix)) == Some(jump.as_str()),
                "Kill switch is not first in {chain}"
            );
            let prefix = format!("-A {target} ");
            ensure!(
                chain_rules(live, &prefix).eq(chain_rules(rules, &prefix)),
                "Kill switch rules changed in {target}"
            );
        }
    }
    Ok(())
}

fn guard_cleanup_path(v6: bool) -> std::path::PathBuf {
    event_path(if v6 {
        "guard-cleanup-v6"
    } else {
        "guard-cleanup-v4"
    })
}

fn needs_ipv6_guard(hold: bool, active: bool, tools: bool, tables: Option<&str>) -> bool {
    if hold {
        return active || (tools && tables.is_some());
    }
    // An unloaded filter table cannot retain a previous guard. When the
    // table exists, losing the tools is not proof that the hooks are gone.
    tables.is_some_and(|s| proc_table_contains_token(s, "filter"))
}

async fn sync_guard_family(v6: bool, active: bool, desired: Option<&str>) -> Result<()> {
    let cleanup = guard_cleanup_path(v6);
    if desired.is_none() && !cleanup.try_exists()? {
        return Ok(());
    }
    let (bin, restore) = select_iptables_pair(v6);
    if v6 {
        let tables = match std::fs::read_to_string("/proc/net/ip6_tables_names") {
            Ok(s) => Some(s),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        };
        if !needs_ipv6_guard(
            desired.is_some(),
            active,
            bin.is_some() && restore.is_some(),
            tables.as_deref(),
        ) {
            if desired.is_none() {
                std::fs::remove_file(cleanup)?;
            }
            return Ok(());
        }
    }
    let bin = bin.ok_or_else(|| anyhow::anyhow!("Missing iptables"))?;
    let before = listing(&bin, "filter").await?;
    // Record a cleanup obligation before the first possible mutation, even
    // if the subsequent readback fails. This is not a successful-block flag.
    if desired.is_some() {
        crate::crypto_gen::write_bytes_with_mode_if_changed(&cleanup, b"1\n", 0o600)?;
    }
    // Keep counters intact across periodic checks of a healthy guard.
    if verify_guard(&before, desired).is_err() {
        let restore = restore.ok_or_else(|| anyhow::anyhow!("Missing iptables-restore"))?;
        let transaction = guard_transaction(&before, desired)?;
        run_stdin_command(&restore, &["--noflush"], &transaction).await?;
        verify_guard(&listing(&bin, "filter").await?, desired)?;
    }
    if desired.is_none() {
        std::fs::remove_file(cleanup)?;
    }
    Ok(())
}

fn policy_guard(
    ifaces: &[String],
    store: &RouterStoreData,
    v6: bool,
    scope: Option<&Scope>,
) -> String {
    // NDM owns the full connmark. Its absence of a TProxy bit cannot prove
    // that an established connection went direct before the failure.
    compile_guard(ifaces, Some(store), v6, scope, false)
}

pub(super) async fn sync_guard(store: &RouterStoreData, hold: bool) -> Result<()> {
    let s = &store.settings;
    let plan = if hold {
        Some((
            kill_switch_source_interfaces(s),
            keenetic_policy::guard_scope(s).await,
        ))
    } else {
        None
    };
    let dual = hold
        && crate::store::resolve_effective_ipv6_state(
            s,
            crate::store::detect_wan6_runtime_available(),
        )
        .is_active();
    let mut errors = Vec::new();
    for v6 in [false, true] {
        let desired = plan
            .as_ref()
            .map(|(ifaces, scope)| policy_guard(ifaces, store, v6, scope.as_ref()));
        // A failure in one family must neither widen the scope nor skip the other.
        if let Err(err) = sync_guard_family(v6, dual, desired.as_deref()).await {
            let family = if v6 { "IPv6" } else { "IPv4" };
            errors.push(format!("{family}: {err:#}"));
        }
    }
    ensure!(
        errors.is_empty(),
        "{}: {}",
        s.policy_text(
            "Не удалось обновить аварийную блокировку",
            "Kill switch update failed"
        ),
        errors.join(", ")
    );
    Ok(())
}

pub(crate) async fn refresh_if_needed(
    core: &crate::core_mgr::CoreManager,
    periodic: bool,
) -> Result<()> {
    if !crate::platform::is_keenetic() || core.is_manually_stopped() {
        return Ok(());
    }
    refresh_with(
        core,
        periodic,
        &event_path("pending"),
        check_or_repair,
        sync_guard,
    )
    .await
}

async fn refresh_with(
    core: &crate::core_mgr::CoreManager,
    periodic: bool,
    pending: &Path,
    check: impl AsyncFnOnce(&mut RouterStoreData) -> Result<()>,
    sync: impl AsyncFnOnce(&RouterStoreData, bool) -> Result<()>,
) -> Result<()> {
    let event = std::fs::remove_file(pending).is_ok();
    if !periodic && !event {
        return Ok(());
    }
    let _guard = core.reload_lock.lock().await;
    let mut store = {
        let d = core.state.data.read().await;
        if !d.settings.selected_policies() {
            return Ok(());
        }
        Box::new(d.clone())
    };
    if core.is_manually_stopped() {
        return Ok(());
    }
    let result = check(&mut store).await;
    if let Err(err) = &result {
        keenetic_policy::apply_failed().await;
        if direct_fallback_veto(&store).is_some()
            && let Err(guard) = sync(&store, true).await
        {
            anyhow::bail!("{err:#}. {guard:#}");
        }
    } else if !core.is_manually_stopped() {
        // A healthy NDM classifier says nothing about recovery of the core.
        // Safe minimal still routes directly, and NDM may have lost a hook.
        let minimal = core.state.live.read().await.safe_minimal_active;
        let hold = minimal && direct_fallback_veto(&store).is_some();
        if let Err(err) = sync(&store, hold).await {
            keenetic_policy::apply_failed().await;
            return Err(err);
        }
    }
    result
}

async fn check_or_repair(store: &mut RouterStoreData) -> Result<()> {
    let (scope, stale) = keenetic_policy::runtime(&store.settings).await?;
    store.settings.keenetic_scope = Some(scope.clone());
    if let Some(expected) = keenetic_policy::applied_rules(&scope).await
        && let Ok(actual) = check_kernel(store, stale.then_some(&scope), Check::Refresh).await
        && actual == expected
        && check_iptables_active("tproxy").await
    {
        return Ok(());
    }
    reconcile_iptables_network_stack(store).await
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> RouterStoreData {
        let mut d = RouterStoreData::factory_defaults();
        let s = &mut d.settings;
        s.proxy_mode = "tproxy".into();
        s.keenetic_policy_mode = "selected".into();
        s.source_network_interfaces = vec!["br0".into()];
        s.keenetic_policy_ids = vec!["Policy2".into()];
        s.keenetic_scope = Some(Scope {
            bindings: [("Policy2".into(), 0xffffaaa)].into(),
            denied: ["aa:bb:cc:dd:ee:01".into()].into(),
            ..Default::default()
        });
        s.excluded_ips = vec!["192.0.2.0/28".into(), "aa:bb:cc:dd:ee:02".into()];
        s.fakeip_enabled = true;
        s.dont_touch_dhcp = false;
        s.routing_strategy = "full_tunnel".into();
        s.disable_quic_mode = "all".into();
        d
    }

    fn ndm(v6: bool) -> String {
        let name = anchor(v6);
        format!(
            "-A PREROUTING -j FIRST\n-A PREROUTING -j {name}\n-A PREROUTING -j LAST\n-A {name} -i br0 -j MARK --set-xmark 0xffffaaa/0xffffffff\n-A {name} -i br0 -j CONNMARK --save-mark --nfmask 0xffffffff --ctmask 0xffffffff\n"
        )
    }

    #[test]
    fn hook_migration_is_atomic_and_rejects_partial_or_wrong_family_classifiers() {
        for v6 in [false, true] {
            let native = ndm(v6);
            let live = format!("{DIVERT}\n{PRE}\n{native}");
            assert_eq!(classifier(&live, v6).unwrap().0, 3);
            assert!(!ordered(&live, v6));
            let mut section = "*mangle\nCOMMIT\n".to_string();
            move_hooks(&mut section, &live, v6, true, false).unwrap();
            assert_eq!(
                section,
                "*mangle\n-D PREROUTING -p tcp -m socket -j TACHYON_DIVERT\n-D PREROUTING -j TACHYON_PREROUTING\n-I PREROUTING 3 -j TACHYON_PREROUTING\nCOMMIT\n"
            );
            let active = native.replace(
                "-A PREROUTING -j LAST",
                &format!("{PRE}\n-A PREROUTING -j LAST"),
            );
            assert!(ordered(&active, v6));
            assert!(!ordered(&active, !v6));
            assert!(!ordered(&format!("{PRE}\n{active}"), v6));
            assert!(!ordered(&format!("{DIVERT}\n{active}"), v6));
            assert!(classifier(&active.replace("--save-mark", "--restore-mark"), v6).is_err());
            assert!(
                classifier(&active.replace("--ctmask 0xffffffff", "--ctmask 0xff"), v6).is_err()
            );
            assert!(classifier(&active, !v6).is_err());
            let mut back = "*mangle\nCOMMIT\n".to_string();
            move_hooks(&mut back, &active, v6, false, false).unwrap();
            assert!(back.contains("-I PREROUTING 1 -j TACHYON_PREROUTING"));
        }
    }

    #[test]
    fn clientless_classifier_keeps_hook_and_rejects_partial_updates() {
        for v6 in [false, true] {
            let name = anchor(v6);
            let empty = format!("-N {name}\n-A PREROUTING -j {name}\n");
            let (pos, marks) = classifier(&empty, v6).unwrap();
            assert_eq!(pos, 2);
            assert!(marks.is_empty());
            let reset = format!("-N {name}\n{}", ndm(v6).replace("0xffffaaa", "0x0"));
            assert!(classifier(&reset, v6).unwrap().1.is_empty());
            for rule in [
                "-j MARK --set-mark 0x1",
                "-j MARK --set-xmark 0x1/0xff",
                "-j CONNMARK --save-mark",
            ] {
                assert!(classifier(&format!("{empty}-A {name} {rule}"), v6).is_err());
                assert!(classifier(&format!("{}-A {name} {rule}", ndm(v6)), v6).is_err());
            }
            assert!(classifier(&format!("{empty}{empty}"), v6).is_err());
        }
    }

    #[test]
    fn a_verified_retry_is_success_only_for_the_requested_scope() {
        let scope = sample().settings.keenetic_scope.unwrap();
        let retry = |result, previous: &Scope| {
            retry_result(
                anyhow::anyhow!("NDM reset"),
                result,
                Some(&scope),
                Some(previous),
            )
        };
        retry(Ok(()), &scope).unwrap();
        let failure = retry(Err(anyhow::anyhow!("restore failed")), &scope).unwrap_err();
        assert!(failure.to_string().contains("restore failed"));
        let mut other = scope.clone();
        other.bindings.insert("Policy1".into(), 0xffffaab);
        assert!(retry(Ok(()), &other).is_err());
        let mut other = scope.clone();
        other.denied.clear();
        assert!(retry(Ok(()), &other).is_err());
    }

    #[test]
    fn deletion_of_last_id_leaves_only_router_reentry_without_native_marks() {
        let mut d = sample();
        d.settings.keenetic_scope = None;
        assert!(!empty_selection(&d));
        d.settings.keenetic_scope = Some(Scope::default());
        assert!(empty_selection(&d));
        let no_classifier = format!("-A PREROUTING -j {}\n", anchor(false));
        assert!(classifier(&no_classifier, false).is_err());
        let mut rules = compile_iptables_tproxy_ruleset(&d, false, 1053).0;
        move_hooks(
            &mut rules,
            &no_classifier,
            false,
            !empty_selection(&d),
            false,
        )
        .unwrap();
        assert!(rules.contains("-I PREROUTING 1 -j TACHYON_PREROUTING"));
        let live = format!("{PRE}\n{no_classifier}{rules}");
        assert!(ordered(&live, false));
        assert!(!ordered(
            &format!("{live}\n-A TACHYON_PREROUTING -i br0 -j TACHYON_TPROXY"),
            false
        ));
        assert!(!rules.contains("-m connmark"));
    }

    #[test]
    fn empty_target_chains_are_drift_even_when_their_jumps_survive() {
        let d = sample();
        let nat = compile_iptables_tproxy_ruleset(&d, false, 1053).0;
        verify_dns_targets(&nat, &d, false, false).unwrap();
        let partial = nat.replace(
            "-p udp --dport 53 -j REDIRECT",
            "-p udp --dport 53 -j RETURN",
        );
        assert!(verify_dns_targets(&partial, &d, false, false).is_err());
        let flushed = nat
            .lines()
            .filter(|l| !l.starts_with("-A TACHYON_POLICY_DNS "))
            .collect::<Vec<_>>()
            .join("\n");
        verify_dispatch(&flushed, &d, "TACHYON_DNS_NAT", "TACHYON_POLICY_DNS", false).unwrap();
        assert!(verify_dns_targets(&flushed, &d, false, false).is_err());
        let rules = compile_iptables_v6_leak_guard_ruleset(&d, &EntwareNetCaps::full_for_preview());
        verify_leak_guard(&rules).unwrap();
        verify_leak_guard(&rules.replace("REJECT", "DROP")).unwrap();
        let empty = rules.replace("-A TACHYON_POLICY_FWD -j REJECT", "");
        verify_dispatch(&empty, &d, "TACHYON_FORWARD", "TACHYON_POLICY_FWD", true).unwrap();
        assert!(verify_leak_guard(&empty).is_err());
    }

    #[test]
    fn dns_redirects_must_match_sources_and_precede_the_lan_fallback() {
        let mut d = sample();
        d.sections.push(crate::store::RoutingSection {
            action: "dns".into(),
            enabled: true,
            dns_use_wan: true,
            source_ip_cidr: vec!["192.0.2.45/32".into(), "2001:db8::45/64".into()],
            ..Default::default()
        });
        let (v4, v6) = compile_iptables_tproxy_ruleset(&d, true, 1053);
        for (v6, rules, src, canonical, other) in [
            (false, v4, "192.0.2.45/32", "192.0.2.45", "192.0.2.46/32"),
            (
                true,
                v6.unwrap(),
                "2001:db8::45/64",
                "2001:db8::/64",
                "2001:db8:1::/64",
            ),
        ] {
            let live = rules
                .replace(src, canonical)
                .replace("-p udp --dport", "-p udp -m udp --dport")
                .replace("-p tcp --dport", "-p tcp -m tcp --dport");
            let verify = |s: &str| verify_dns_targets(s, &d, v6, true);
            verify(&live).unwrap();
            let source = format!("-A TACHYON_POLICY_DNS -s {canonical} -p udp ");
            let line = live.lines().find(|l| l.starts_with(&source)).unwrap();
            let stale = live.replace(line, &line.replace(canonical, other));
            assert!(verify(&stale).is_err());
            let shadowed = format!("{}\n{line}", live.replace(line, ""));
            assert!(verify(&shadowed).is_err());
        }
    }

    #[test]
    fn filter_hooks_keep_the_guard_and_firmware_order_and_only_replace_exact_duplicates() {
        let live = "-A FORWARD -j TACHYON_KILLSWITCH\n\
                    -A FORWARD -j NDM\n\
                    -A FORWARD -j TACHYON_FORWARD\n\
                    -A FORWARD -i br1 -j TACHYON_FORWARD\n\
                    -A FORWARD -j TACHYON_FORWARD\n\
                    -A INPUT -j TACHYON_KILLSWITCH_IN\n\
                    -A INPUT -j NDM\n";
        assert!(verify_filter_hooks(live).is_err());
        let mut rules = "*filter\n-F TACHYON_INPUT\nCOMMIT\n".to_owned();
        prepare_filter_hooks(&mut rules, live).unwrap();
        assert_eq!(
            rules,
            "*filter\n-F TACHYON_INPUT\n\
             -D FORWARD -j TACHYON_FORWARD\n\
             -D FORWARD -j TACHYON_FORWARD\n\
             -I FORWARD 3 -j TACHYON_FORWARD\n\
             -I INPUT 2 -j TACHYON_INPUT\nCOMMIT\n"
        );
        let both = "-A FORWARD -j TACHYON_FORWARD\n-A INPUT -j TACHYON_INPUT\n";
        verify_filter_hooks(both).unwrap();
        let saved = rules.clone();
        prepare_filter_hooks(&mut rules, both).unwrap();
        assert_eq!(rules, saved);
        assert!(verify_filter_hooks(&format!("{both}{both}")).is_err());
        assert!(verify_filter_hooks("-A FORWARD -j TACHYON_FORWARD").is_err());
        assert!(ordered_dns(&format!("{DNS}\n-A PREROUTING -j NDM")));
        assert!(!ordered_dns(&format!("{DNS}\n-A PREROUTING -j NDM\n{DNS}")));
        assert!(!ordered_dns(&format!("-A PREROUTING -j NDM\n{DNS}")));
    }

    #[test]
    fn changing_wan6_cannot_silently_skip_a_committed_family() {
        let d = sample();
        let (v4, v6) = compile_iptables_tproxy_ruleset(&d, true, 1053);
        let guard = compile_iptables_v6_leak_guard_ruleset(&d, &EntwareNetCaps::full_for_preview());
        for (plan, expected) in [(None, None), (Some(guard), Some(false)), (v6, Some(true))] {
            let scripts = (v4.clone(), plan);
            for (inspect, dual) in [(false, false), (true, false), (true, true)] {
                assert_eq!(
                    Check::Installed(&scripts)
                        .verify_ipv6(inspect, dual)
                        .is_ok(),
                    expected == inspect.then_some(dual)
                );
            }
        }
    }

    #[test]
    fn never_learn_a_partial_install_as_the_reference_after_an_ndm_reset() {
        let plan = "*mangle\n-F TACHYON_TPROXY\n\
                    -A TACHYON_TPROXY -p tcp -j TPROXY --on-port 1602\n\
                    -A TACHYON_TPROXY -p udp -j TPROXY --on-port 1602\nCOMMIT\n\
                    *filter\n-F TACHYON_POLICY_FWD\n\
                    -A TACHYON_POLICY_FWD -p udp --dport 853 -j REJECT\nCOMMIT\n";
        let scripts = (plan.to_owned(), Some(plan.to_owned()));
        let check = Check::Installed(&scripts);
        let tcp = "-A TACHYON_TPROXY -p tcp -j TPROXY --on-port 1602";
        let udp = "-A TACHYON_TPROXY -p udp -j TPROXY --on-port 1602";
        let mangle = |live: &str| check.record(&mut Sha256::new(), false, "mangle", live);
        mangle(&format!("{tcp}\n{udp}")).unwrap();
        assert!(mangle(tcp).is_err());
        assert!(mangle(&format!("{udp}\n{tcp}")).is_err());
        let filter = |live: &str| check.record(&mut Sha256::new(), true, "filter", live);
        let actual = "-A TACHYON_POLICY_FWD -p udp -m udp --dport 853 -j REJECT --reject-with icmp6-port-unreachable";
        filter(actual).unwrap();
        assert!(filter("-N TACHYON_POLICY_FWD").is_err());
        assert!(filter(&actual.replace("-j REJECT", "-j RETURN")).is_err());
    }

    #[test]
    fn rule_fingerprint_tracks_payload_order_family_and_table_but_not_ndm_or_guards() {
        let fingerprint = |v6, table: &str, rules: &str| {
            let mut hash = Sha256::new();
            Check::Refresh.record(&mut hash, v6, table, rules).unwrap();
            hash.finalize()
        };
        let udp = "-A TACHYON_TPROXY -p udp -j TPROXY --on-port 1602";
        let end = "-A TACHYON_TPROXY -j RETURN";
        let rules = format!("{udp}\n{end}");
        let expected = fingerprint(false, "mangle", &rules);
        let changed = format!(
            "{}-A INPUT -j TACHYON_KILLSWITCH_IN\n-A TACHYON_KILLSWITCH_IN -j DROP\n{rules}",
            ndm(false)
        );
        assert_eq!(expected, fingerprint(false, "mangle", &changed));
        assert_ne!(expected, fingerprint(true, "mangle", &rules));
        assert_ne!(expected, fingerprint(false, "filter", &rules));
        assert_ne!(expected, fingerprint(false, "mangle", end));
        assert_ne!(
            expected,
            fingerprint(false, "mangle", &format!("{end}\n{udp}"))
        );
        assert_ne!(
            expected,
            fingerprint(false, "mangle", &rules.replace("1602", "1603"))
        );
    }

    #[test]
    fn forward_gate_accepts_host_masks_printed_by_iptables() {
        let mut d = sample();
        d.settings.excluded_ips = vec!["192.0.2.10".into(), "2001:db8::1".into()];
        let (v4, v6) = compile_iptables_tproxy_ruleset(&d, true, 1053);
        for (v6, rules, ip, mask) in [
            (false, v4, "192.0.2.10", 32),
            (true, v6.unwrap(), "2001:db8::1", 128),
        ] {
            let rule = format!("-A TACHYON_FORWARD -s {ip} ");
            assert!(rules.contains(&rule));
            let live = rules.replace(&rule, &format!("-A TACHYON_FORWARD -s {ip}/{mask} "));
            verify_dispatch(&live, &d, "TACHYON_FORWARD", "TACHYON_POLICY_FWD", v6).unwrap();
        }
    }

    #[test]
    fn forward_gate_accounts_for_an_explicit_catch_all_exclusion() {
        let mut d = sample();
        d.settings.excluded_ips = vec!["0.0.0.0/0".into(), "::/0".into()];
        let (v4, v6) = compile_iptables_tproxy_ruleset(&d, true, 1053);
        for (v6, rules, net) in [(false, v4, "0.0.0.0/0"), (true, v6.unwrap(), "::/0")] {
            let entry = "-A TACHYON_FORWARD";
            let excluded = format!("{entry} -s {net} -j RETURN");
            assert!(rules.contains(&excluded));
            let live = rules.replace(&excluded, &format!("{entry} -j RETURN"));
            let verify =
                |live: &str| verify_dispatch(live, &d, "TACHYON_FORWARD", "TACHYON_POLICY_FWD", v6);
            verify(&live).unwrap();
            assert!(verify(&rules.replace(&excluded, "")).is_err());
        }
    }

    #[test]
    fn a_matching_jump_cannot_hide_a_shadowed_policy_or_moved_access_check() {
        let d = sample();
        let rules = compile_iptables_tproxy_ruleset(&d, false, 1053).0;
        for (entry, target) in [
            ("TACHYON_PREROUTING", "TACHYON_TPROXY"),
            ("TACHYON_DNS_NAT", "TACHYON_POLICY_DNS"),
            ("TACHYON_FORWARD", "TACHYON_POLICY_FWD"),
        ] {
            let verify = |s: &str| verify_dispatch(s, &d, entry, target, false);
            let denied = format!("-A {entry} -m mac --mac-source aa:bb:cc:dd:ee:01 -j RETURN");
            let early = format!("-A {entry} -j RETURN");
            verify(&rules.replace(&denied, &denied.replace("aa:bb:cc:dd:ee", "AA:BB:CC:DD:EE")))
                .unwrap();
            assert!(
                verify(&rules.replace(&denied, &format!("{early}\n{denied}"))).is_err(),
                "{entry}"
            );
            assert!(
                verify(&format!("{}\n{denied}", rules.replace(&denied, ""))).is_err(),
                "{entry}"
            );
        }
    }

    #[test]
    fn detect_drift_in_scoped_rules_even_if_the_jumps_survive() {
        let d = sample();
        let rules = compile_iptables_tproxy_ruleset(&d, false, 1053).0;
        let verify =
            |s: &str| verify_dispatch(s, &d, "TACHYON_PREROUTING", "TACHYON_TPROXY", false);
        assert!(verify(&rules).is_ok());
        assert!(verify(&rules.replace("0xffffaaa", "0xffffaab")).is_err());
        assert!(verify(&rules.replace("aa:bb:cc:dd:ee:01", "aa:bb:cc:dd:ee:03")).is_err());
        assert!(
            verify(&format!(
                "{rules}\n-A TACHYON_PREROUTING -i br0 -j TACHYON_TPROXY"
            ))
            .is_err()
        );
        assert!(matches_available(
            "conntrack\nconnmark\nmark\nmac\naddrtype",
            true
        ));
        assert!(!matches_available("conntrack\nmark\nmac\naddrtype", true));
        assert!(matches_available("conntrack\nconnmark\nmac", false));
        assert!(!matches_available("conntrack\nconnmark\nmac", true));
    }
    #[test]
    fn all_policies_filter_tproxy_without_testing_tunnel_bits_in_ndm_marks() {
        let mut d = sample();
        d.settings.keenetic_policy_mode = "all".into();
        d.settings.dns_intercept_all_mode = "on".into();
        let mut rules = String::new();
        append_tproxy_input_filters(
            &mut rules,
            &d,
            &["br0".into()],
            &EntwareNetCaps::full_for_preview(),
            true,
        );
        assert_eq!(rules.lines().count(), 3);
        assert!(rules.lines().all(|l| {
            l.starts_with("-A TACHYON_INPUT -i br0 -m mark --mark 0x20000000/0x20000000 -p ")
        }));
        assert!(!rules.contains("connmark"));
        rules.clear();
        append_webrtc_tunnel_returns(&mut rules, true);
        assert!(rules.contains("--mark 0x00200000 -j RETURN"));
        assert!(rules.contains("--mark 0x00300000 -j RETURN"));
        assert!(!rules.contains('/'));
        rules.clear();
        append_webrtc_tunnel_returns(&mut rules, false);
        assert!(rules.contains("--mark 0x00200000/0x00200000 -j RETURN"));
        assert!(rules.contains("--mark 0x00300000/0x00ff0000 -j RETURN"));
    }

    #[test]
    fn tproxy_input_filters_follow_the_policy_and_leave_local_services_alone() {
        let mut d = sample();
        d.settings.webrtc_leak_protect_mode = "on".into();
        d.settings.dns_intercept_all_mode = "on".into();
        d.settings.route_router_traffic = true;
        let (v4, v6) = compile_iptables_tproxy_ruleset(&d, true, 1053);
        for (rules, ips) in [(v4, DOH_IPS_V4), (v6.unwrap(), DOH_IPS_V6)] {
            let gate = "-A TACHYON_INPUT -i br0 -m mark --mark 0x20000000/0x20000000 -m conntrack --ctdir ORIGINAL -m connmark --mark 0xffffaaa/0xdfffffff";
            let end = rules.find("-A TACHYON_INPUT -i br0 -j RETURN").unwrap();
            for action in [
                "-p tcp --dport 853 -j REJECT",
                "-p udp --dport 853 -j REJECT",
                "-p udp -j TACHYON_WEBRTC",
            ] {
                assert!(rules[..end].contains(&format!("{gate} {action}")));
            }
            assert!(!rules.contains("-A TACHYON_INPUT -p udp --dport 853"));
            assert!(!rules.contains("0xffffaab"));
            for ip in ips {
                assert!(rules.contains(&format!(
                    "-A TACHYON_POLICY_FWD -d {ip} -p tcp -m multiport --dports 443,853 -j REJECT"
                )));
            }
            let reply = rules
                .find("-A TACHYON_OUTPUT -o br0 -m conntrack --ctdir REPLY -j RETURN")
                .unwrap();
            assert!(reply < rules.find("-A TACHYON_OUTPUT -p tcp -j MARK").unwrap());
        }
        let mut caps = EntwareNetCaps::full_for_preview();
        caps.has_reject = false;
        caps.has_multiport = false;
        let rules = compile_iptables_tproxy_ruleset_with_caps(&d, false, 1053, &caps).0;
        assert!(rules.contains("0xffffaaa/0xdfffffff -p udp --dport 853 -j DROP"));
        assert!(rules.contains("-A TACHYON_WEBRTC -p udp --dport 3478 -j DROP"));
        d.settings.dns_intercept_all_mode = "off".into();
        d.settings.webrtc_leak_protect_mode = "off".into();
        d.settings.route_router_traffic = false;
        let rules = compile_iptables_tproxy_ruleset(&d, false, 1053).0;
        assert!(!rules.contains("-A TACHYON_INPUT -i br0 -m mark"));
        assert!(!rules.contains("TACHYON_WEBRTC"));
        assert!(!rules.contains("-A TACHYON_OUTPUT -o br0 -m conntrack --ctdir REPLY"));
    }

    #[test]
    fn exact_original_lan_gate_precedes_socket_fakeip_and_both_dns_redirects() {
        let mut d = sample();
        d.sections.push(crate::store::RoutingSection {
            action: "dns".into(),
            enabled: true,
            dns_use_wan: true,
            source_ip_cidr: vec!["192.0.2.45/32".into()],
            ..Default::default()
        });
        let (v4, v6) = compile_iptables_tproxy_ruleset(&d, true, 1053);
        for rules in [&v4, &v6.unwrap()] {
            let mark =
                "-i br0 -m conntrack --ctdir ORIGINAL -m connmark --mark 0xffffaaa/0xdfffffff";
            assert!(rules.contains(&format!(
                "-A TACHYON_PREROUTING {mark} -m mark --mark 0xffffaaa -j TACHYON_TPROXY"
            )));
            assert!(rules.contains(&format!("-A TACHYON_DNS_NAT {mark} -j TACHYON_POLICY_DNS")));
            assert!(rules.contains(&format!("-A TACHYON_FORWARD {mark} -j TACHYON_POLICY_FWD")));
            assert!(!rules.contains("0xffffaab"));
            assert!(rules.contains("-A TACHYON_POLICY_FWD -p udp --dport 443 -j REJECT"));
            assert!(!rules.contains("-A TACHYON_FORWARD -p udp --dport 443"));
            assert!(rules.contains("-A TACHYON_DIVERT -j MARK --set-xmark 0x20000000/0x20000000"));
            let socket = rules
                .find("-A TACHYON_TPROXY -p tcp -m socket -j TACHYON_DIVERT")
                .unwrap();
            assert!(rules.find("aa:bb:cc:dd:ee:01 -j RETURN").unwrap() < socket);
            assert!(
                rules
                    .find("--match-set tachyon_excl_mac src -j RETURN")
                    .unwrap()
                    < socket
            );
            assert!(rules.find(" -j TPROXY ").unwrap() > socket);
            assert!(!rules.contains("-A TACHYON_TPROXY -m mark --mark 0x00080000"));
            assert!(!rules.contains("-A TACHYON_DNS_NAT -i br0 -p"));
            assert!(rules.contains(&format!(
                "-A TACHYON_DIVERT -j CONNMARK --set-xmark {CT_TPROXY_MARK_MASKED}"
            )));
            assert!(
                rules
                    .lines()
                    .filter(|l| l.contains("-j CONNMARK"))
                    .all(|l| l.ends_with(&format!("--set-xmark {CT_TPROXY_MARK_MASKED}")))
            );
            assert!(rules.contains(
                "-A TACHYON_POLICY_DNS -i br0 -p tcp --dport 53 -j REDIRECT --to-ports 1053"
            ));
        }
        for proto in ["tcp", "udp"] {
            assert!(
                v4.contains(&format!(
                    "-p {proto} --dport 53 -j REDIRECT --to-ports 1603"
                )),
                "expected IPv4 DNS redirect rule for {proto}"
            );
        }
    }

    #[test]
    fn selective_mac_targets_follow_the_same_policy_in_both_families() {
        let mut d = sample();
        d.settings.routing_strategy = "split".into();
        d.settings.selective_tproxy = true;
        d.sections = vec![crate::store::RoutingSection {
            enabled: true,
            action: "connection".into(),
            connection_type: "proxy".into(),
            source_macs: vec!["02:00:00:00:00:01".into()],
            user_subnets: vec!["192.0.2.128/25".into(), "2001:db8:23::/64".into()],
            ..Default::default()
        }];
        assert!(crate::net_stack::selective_tproxy_active(&d));
        for selected in [true, false] {
            if !selected {
                d.settings.keenetic_policy_mode = "all".into();
                d.settings.keenetic_scope = None;
            }
            let (v4, v6) = compile_iptables_tproxy_ruleset(&d, true, 1053);
            for (rules, dst, other) in [
                (v4, "192.0.2.128/25", "2001:db8:23::/64"),
                (v6.unwrap(), "2001:db8:23::/64", "192.0.2.128/25"),
            ] {
                assert_eq!(rules.contains("--mark 0xffffaaa/0xdfffffff"), selected);
                assert!(!rules.contains(other));
                for proto in ["tcp", "udp"] {
                    let mac = format!("-m mac --mac-source 02:00:00:00:00:01 -p {proto} -j TPROXY");
                    assert_eq!(rules.matches(&mac).count(), 1, "{dst}: {mac}");
                    assert!(rules.contains(&format!("-p {proto} -d {dst} -j TPROXY")));
                }
            }
        }
    }

    #[test]
    fn selected_to_all_preserves_intercepted_udp_in_both_families() {
        let mut d = sample();
        d.settings.selective_tproxy = false;
        let (v4, v6) = compile_iptables_tproxy_ruleset(&d, true, 1053);
        d.settings.keenetic_policy_mode = "all".into();
        d.settings.keenetic_scope = None;
        let (all4, all6) = compile_iptables_tproxy_ruleset(&d, true, 1053);
        let bit = u32::from_str_radix(&crate::net_stack::CT_TPROXY_MARK[2..], 16).unwrap();
        assert_eq!(POLICY_CONNMARK_MASK, !bit);
        assert_eq!((0xffffaaa | bit) & POLICY_CONNMARK_MASK, 0xffffaaa);
        for (selected, all) in [(v4, all4), (v6.unwrap(), all6.unwrap())] {
            // After NDM rewrites the mark, selected must tag each intercepted
            // datagram before TProxy. Global mode sees this bit before NDM.
            let udp = "-A TACHYON_TPROXY -p udp";
            assert!(selected.contains(&format!(
                "{udp} -j CONNMARK --set-xmark {CT_TPROXY_MARK_MASKED}\n{udp} -j TPROXY "
            )));
            let skip = format!(
                "--ctstate ESTABLISHED,RELATED -m connmark ! --mark {CT_TPROXY_MARK_MASKED} -j RETURN"
            );
            assert!(!selected.contains(&format!("-A TACHYON_TPROXY -m conntrack {skip}")));
            assert!(all.find(&skip).unwrap() < all.find("-p udp -j TPROXY ").unwrap());
        }
    }

    #[test]
    fn external_dns_leaves_tproxy_only_for_active_redirects() {
        let mut d = sample();
        let mut caps = EntwareNetCaps::full_for_preview();
        for (untouched, redirect, port) in [
            (false, true, 1053),
            (true, true, 1053),
            (false, false, 1053),
            (false, true, 0),
        ] {
            d.settings.dont_touch_dhcp = untouched;
            caps.has_redirect = redirect;
            let (v4, v6) = compile_iptables_tproxy_ruleset_with_caps(&d, true, port, &caps);
            let active = !untouched && redirect && port != 0;
            for rules in [v4, v6.unwrap()] {
                for proto in ["tcp", "udp"] {
                    assert_eq!(
                        rules.contains(&format!(
                            "-A TACHYON_TPROXY ! -i lo -p {proto} --dport 53 -j RETURN"
                        )),
                        active
                    );
                    assert_eq!(
                        rules.contains(&format!("-p {proto} --dport 53 -j REDIRECT")),
                        active
                    );
                }
                assert!(rules.contains("-A TACHYON_TPROXY -p tcp -m socket -j TACHYON_DIVERT"));
            }
        }
    }

    #[test]
    fn optional_ipv6_guard_requires_a_backend_and_rechecks_prior_hooks() {
        let filter = Some("mangle\nfilter\n");
        assert!(!needs_ipv6_guard(true, false, false, filter));
        assert!(!needs_ipv6_guard(true, false, true, None));
        assert!(needs_ipv6_guard(true, false, true, filter));
        assert!(needs_ipv6_guard(true, true, false, None));
        assert!(!needs_ipv6_guard(false, false, false, Some("mangle\n")));
        assert!(!needs_ipv6_guard(false, false, true, None));
        assert!(needs_ipv6_guard(false, false, false, filter));
    }

    #[tokio::test]
    async fn periodic_and_ndm_refresh_keep_guard_until_safe_minimal_ends() {
        let dir =
            std::env::temp_dir().join(format!("tachyon-refresh-{:016x}", rand::random::<u64>()));
        std::fs::create_dir(&dir).unwrap();
        let state = crate::store::AppState::load_or_create(dir.join("tachyon.yaml")).unwrap();
        let core = crate::core_mgr::CoreManager::new(state.clone());
        let pending = dir.join("keenetic-policy.pending");
        let mut store = sample();
        store.settings.emergency_direct_bypass = false;
        *state.data.write().await = store;
        state.live.write().await.safe_minimal_active = true;

        let refresh = async |periodic: bool| {
            let mut action = None;
            refresh_with(
                &core,
                periodic,
                &pending,
                async |_| Ok(()),
                async |_, hold| {
                    assert!(core.reload_lock.try_lock().is_err());
                    assert!(state.live.try_write().is_ok());
                    action = Some(hold);
                    Ok(())
                },
            )
            .await
            .unwrap();
            action
        };
        assert_eq!(refresh(true).await, Some(true));
        std::fs::write(&pending, b"1\n").unwrap();
        assert_eq!(refresh(false).await, Some(true));
        assert_eq!(refresh(false).await, None);
        state.live.write().await.safe_minimal_active = false;
        assert_eq!(refresh(true).await, Some(false));

        state.live.write().await.safe_minimal_active = true;
        state.data.write().await.settings.emergency_direct_bypass = true;
        assert_eq!(refresh(true).await, Some(false));
        state
            .data
            .write()
            .await
            .sections
            .push(crate::store::RoutingSection {
                enabled: true,
                action: "proxy".into(),
                fail_policy: "block".into(),
                ..Default::default()
            });
        std::fs::write(&pending, b"1\n").unwrap();
        assert_eq!(refresh(false).await, Some(true));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn guard_replaces_only_its_own_jumps_in_a_single_commit() {
        let live = "-A FORWARD -j TACHYON_KILLSWITCH\n-A FORWARD -j NDM\n-A FORWARD -j TACHYON_KILLSWITCH\n-A INPUT -i lo -j ACCEPT\n";
        let rules = guard_transaction(live, Some("*filter\nCOMMIT\n")).unwrap();
        assert_eq!(
            rules,
            "*filter\n-D FORWARD -j TACHYON_KILLSWITCH\n-D FORWARD -j TACHYON_KILLSWITCH\n-I FORWARD 1 -j TACHYON_KILLSWITCH\n-I INPUT 1 -j TACHYON_KILLSWITCH_IN\nCOMMIT\n"
        );
        let release = guard_transaction(live, None).unwrap();
        assert_eq!(
            release,
            "*filter\n-D FORWARD -j TACHYON_KILLSWITCH\n-D FORWARD -j TACHYON_KILLSWITCH\nCOMMIT\n"
        );
        assert!(verify_guard(live, None).is_err());
        assert!(verify_guard("-A FORWARD -j NDM\n", None).is_ok());
    }

    #[test]
    fn guard_readback_rejects_missing_shadowed_duplicate_or_widened_rules() {
        let d = sample();
        let guard = policy_guard(
            &["br0".into()],
            &d,
            false,
            d.settings.keenetic_scope.as_ref(),
        );
        let input = "-A INPUT -j TACHYON_KILLSWITCH_IN\n";
        let forward = "-A FORWARD -j TACHYON_KILLSWITCH\n";
        let mut live = format!("{input}{forward}");
        for chain in ["TACHYON_KILLSWITCH", "TACHYON_KILLSWITCH_IN"] {
            writeln!(live, "-A {chain} -s 192.0.2.0/28 -j RETURN").unwrap();
            writeln!(
                live,
                "-A {chain} -m mac --mac-source AA:BB:CC:DD:EE:02 -j RETURN"
            )
            .unwrap();
        }
        let mark = "-m conntrack --ctdir ORIGINAL -m connmark --mark 0xffffaaa/0xdfffffff";
        writeln!(live, "-A TACHYON_KILLSWITCH -i br0 -o br0 -j RETURN").unwrap();
        writeln!(live, "-A TACHYON_KILLSWITCH -i br0 {mark} -j DROP").unwrap();
        for port in [53, 853] {
            for protocol in ["udp", "tcp"] {
                writeln!(live, "-A TACHYON_KILLSWITCH_IN -i br0 -p {protocol} {mark} -m {protocol} --dport {port} -j DROP").unwrap();
            }
        }
        verify_guard(&live, Some(&guard)).unwrap();
        for broken in [
            live.replace(input, ""),
            live.replace(forward, ""),
            format!("-A FORWARD -j ACCEPT\n{live}"),
            format!("{live}{input}"),
            live.replace("0xffffaaa", "0xffffaab"),
            live.replace("0xdfffffff", "0xffffffff"),
            live.replace(&format!(" {mark}"), ""),
            live.replace("--dport 853", "--dport 854"),
            live.replace("192.0.2.0/28", "192.0.2.0/24"),
            format!("{live}-A TACHYON_KILLSWITCH -i br0 -j DROP\n"),
        ] {
            assert!(verify_guard(&broken, Some(&guard)).is_err());
        }
    }

    #[test]
    fn fail_closed_when_unresolved_and_filter_only_known_bindings() {
        let d = sample();
        let ifaces = &d.settings.source_network_interfaces;
        let guard = policy_guard(ifaces, &d, false, d.settings.keenetic_scope.as_ref());
        assert!(guard.contains("-m connmark --mark 0xffffaaa/0xdfffffff -j DROP"));
        assert!(!guard.contains("ESTABLISHED,RELATED"));
        assert!(guard.contains("-s 192.0.2.0/28 -j RETURN"));
        assert!(!guard.contains("-i br0 -j DROP"));
        let broad = policy_guard(ifaces, &d, false, None);
        assert!(broad.contains("-i br0 -j DROP"));
        assert!(broad.contains("-i br0 -o br0 -j RETURN"));
        assert!(!broad.contains("--dport 22"));
        let empty = policy_guard(ifaces, &d, false, Some(&Scope::default()));
        assert!(!empty.contains(" -j DROP"));
        let leak = compile_iptables_v6_leak_guard_ruleset(&d, &EntwareNetCaps::full_for_preview());
        assert!(leak.contains("--mark 0xffffaaa/0xdfffffff -j TACHYON_POLICY_FWD"));
        assert!(!leak.contains("-A TACHYON_FORWARD -j REJECT"));
    }

    #[test]
    fn split_multiple_marks_and_legacy_all_preserve_destination_selection() {
        let mut d = sample();
        d.settings.routing_strategy = "split".into();
        d.settings.selective_tproxy = true;
        d.sections.clear();
        d.settings
            .keenetic_scope
            .as_mut()
            .unwrap()
            .bindings
            .insert("Policy1".into(), 0xffffaab);
        let selected = compile_iptables_tproxy_ruleset(&d, false, 1053).0;
        for m in ["0xffffaaa", "0xffffaab"] {
            assert!(selected.contains(&format!(
                "--mark {m}/0xdfffffff -m mark --mark {m} -j TACHYON_TPROXY"
            )));
        }
        assert!(!selected.contains("-A TACHYON_TPROXY -p tcp -j TPROXY"));
        d.settings.keenetic_scope = None;
        let unbound = compile_iptables_tproxy_ruleset(&d, false, 1053).0;
        assert!(
            !unbound
                .lines()
                .any(|l| l.starts_with("-A TACHYON_PREROUTING -i br0 "))
        );
        d.settings.keenetic_policy_mode = "all".into();
        let all = compile_iptables_tproxy_ruleset(&d, false, 1053).0;
        d.settings.keenetic_policy_ids.clear();
        assert_eq!(all, compile_iptables_tproxy_ruleset(&d, false, 1053).0);
        // Global mode still tests its own TProxy bit, never an NDM policy mark.
        assert!(all.contains(&format!("-m connmark ! --mark {CT_TPROXY_MARK_MASKED}")));
        assert!(!all.contains("-m connmark --mark "));
        assert!(!all.contains("TACHYON_POLICY_"));
        assert!(all.contains("-A TACHYON_DIVERT -j MARK --set-mark 0x20000000"));
    }
}
