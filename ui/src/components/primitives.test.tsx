import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { endpoints } from '../api/endpoints';
import { setLang } from '../i18n';
import { closeAllModals, openModal } from '../store/modalStore';
import { dismissToast, getToasts, showToast } from '../store/toastStore';
import { ToastHost } from './ToastHost';
import {
  COMMUNITY_LIST_SUPERSETS,
  CommunityListPicker,
  LIST_CATALOG,
} from './CommunityListPicker';
import { confirmDialog } from './ConfirmDialog';
import { DynamicList } from './DynamicList';
import { ModalActions, ModalHost } from './Modal';
import { SchemaForm, type SchemaField } from './SchemaForm';
import { SearchableMultiSelect } from './SearchableMultiSelect';
import { Select } from './Select';
import { Switch } from './Switch';
import { ThemeModalContent } from './ThemeModal';
import { ConfigHistoryModalContent, isSensitiveFieldName } from './ConfigHistoryModal';
import { Combobox } from './Combobox';
import { CommandPalette } from './CommandPalette';

const FROZEN_DOMAIN_LIST_KEYS = [
  'russia_inside',
  'ukraine_inside',
  'belarus_inside',
  'geoblock',
  'block',
  'ru_blocked',
  'ru_blocked_all',
  'antifilter',
  'refilter',
  'russia_outside',
  'ru_whitelist',
  'ru_banks_gov',
  'ru_domains',
  'ru_only_inside',
  'kz_inside',
  'push',
  'os_updates_cdn',
  'steam_cdn',
  'consoles_cdn',
  'captive_ntp_stun',
  'ai_all',
  'openai',
  'anthropic',
  'google_ai',
  'xai',
  'openrouter',
  'cursor',
  'perplexity',
  'copilot',
  'deepseek',
  'qwen',
  'kimi',
  'midjourney',
  'elevenlabs',
  'ai_video',
  'ai_cloud_gpu',
  'huggingface',
  'youtube',
  'youtube_images',
  'twitch',
  'twitch_ads',
  'kick',
  'spotify',
  'soundcloud_music',
  'podcasts_radio',
  'netflix',
  'streaming_west',
  'tmdb_metadata',
  'rutracker_lampa',
  'books_archives',
  'patreon_creators',
  'tiktok',
  'hdrezka',
  'anime',
  'pinterest',
  'discord',
  'discord_voice',
  'telegram',
  'meta',
  'whatsapp',
  'messengers',
  'twitter',
  'reddit',
  'zoom_teams',
  'google_meet',
  'linkedin',
  'games_all',
  'consoles_all',
  'steam',
  'cs2_dota2',
  'epicgames',
  'ubisoft',
  'warthunder',
  'blizzard',
  'callofduty',
  'riot',
  'origin',
  'xbox',
  'playstation',
  'nintendo',
  'handheld_consoles',
  'console_homebrew',
  'meta_quest',
  'gog',
  'wargaming',
  'hoyoverse',
  'netease_tencent_games',
  'japanese_publishers',
  'minecraft',
  'rockstar',
  'pubg',
  'survival_coop',
  'mmorpg',
  'fighting_racing',
  'strategy_sim',
  'chess_boardgames',
  'game_backends',
  'gaming_mods_stats',
  'roblox',
  'supercell',
  'escapefromtarkov',
  'faceit',
  'apple',
  'microsoft',
  'google_services',
  'google_play',
  'github',
  'docker',
  'jetbrains',
  'gitlab_notion',
  'figma_adobe',
  'gamedev_3d',
  'pkg_registries',
  'paas_db',
  'linux_repos',
  'captcha_auth',
  'cloud_gaming_remote',
  'cloud_phones_emulators',
  'antidetect_browsers',
  'cloud_storage',
  'security_passwords',
  'smarthome_iot',
  'smarttv_apps',
  'tv_boxes',
  'smart_cars',
  'hodca',
  'doh_dot_dns',
  'cdn_all',
  'cloudflare',
  'cloudfront',
  'aws',
  'gcp',
  'akamai',
  'fastly',
  'bunny',
  'cdn77',
  'cdn_web_assets',
  'hetzner',
  'ovh',
  'digitalocean',
  'vps_clouds',
  'speedtest',
  'crypto',
  'paypal_fintech',
  'travel_booking',
  'shopping_global',
  'edtech_learning',
  'freelance_remote',
  'sports_fitness',
  'news',
  'torrent',
  'tor',
  'porn',
  'ads_hagezi_pro',
  'ads_hagezi_ultimate',
  'ads_hagezi_light',
  'oisd_big',
  'android_ads_block',
  'gambling_block',
  'phishing_malware_block',
  'telemetry_mobile_block',
  'win_spy',
  'xiaomi_smarttv_ads',
  'et_spamhaus_block',
  'hagezi_tif_ip_block',
  'botnet_attackers_ip_block',
] as const;

const mountedRoots: HTMLElement[] = [];

function mount(vnode: preact.ComponentChild): HTMLElement {
  const container = document.createElement('div');
  document.body.appendChild(container);
  mountedRoots.push(container);
  act(() => {
    render(vnode, container);
  });
  return container;
}

function setInputValue(el: HTMLInputElement, value: string): void {
  act(() => {
    el.value = value;
    el.dispatchEvent(new Event('input', { bubbles: true }));
    el.dispatchEvent(new Event('change', { bubbles: true }));
  });
}

describe('native UI primitives', () => {
  beforeEach(async () => {
    await setLang('ru');
    closeAllModals();
    for (const toast of getToasts()) {
      dismissToast(toast.id);
    }
    document.body.style.overflow = '';
    document.body.innerHTML = '';
  });

  afterEach(() => {
    while (mountedRoots.length > 0) {
      const container = mountedRoots.pop();
      if (container) {
        act(() => {
          render(null, container);
        });
        container.remove();
      }
    }
    closeAllModals();
    for (const toast of getToasts()) {
      dismissToast(toast.id);
    }
    document.body.style.overflow = '';
    document.body.innerHTML = '';
    vi.restoreAllMocks();
  });

  describe('SchemaForm', () => {
    it('hides field when depends returns false and shows it when proxy_mode flips to tun', () => {
      const fields: SchemaField[] = [
        {
          key: 'proxy_mode',
          label: 'Режим',
          type: 'select',
          options: [
            { value: 'tproxy', label: 'TProxy' },
            { value: 'tun', label: 'TUN' },
          ],
        },
        {
          key: 'tun_mtu',
          label: 'MTU интерфейса',
          type: 'number',
          depends: (values) => values.proxy_mode === 'tun',
        },
      ];

      const onChange = vi.fn();
      const root = mount(
        <SchemaForm
          fields={fields}
          values={{ proxy_mode: 'tproxy', tun_mtu: 1400 }}
          onChange={onChange}
        />,
      );

      expect(root.textContent).not.toContain('MTU интерфейса');

      act(() => {
        render(
          <SchemaForm
            fields={fields}
            values={{ proxy_mode: 'tun', tun_mtu: 1400 }}
            onChange={onChange}
          />,
          root,
        );
      });

      expect(root.textContent).toContain('MTU интерфейса');
    });

    it('renders safe anchor links from description and strips script tags and javascript URLs', () => {
      const fields: SchemaField[] = [
        {
          key: 'yacd_url',
          label: 'Панель управления',
          type: 'text',
          description:
            'Откройте <a href="http://127.0.0.1:9090/ui">панель</a> и <a href="javascript:alert(1)">плохую ссылку</a><script>window.__xss=1</script>',
        },
      ];

      const root = mount(
        <SchemaForm
          fields={fields}
          values={{ yacd_url: 'http://127.0.0.1:9090/ui' }}
          onChange={vi.fn()}
        />,
      );

      const anchors = Array.from(root.querySelectorAll('a'));
      expect(anchors).toHaveLength(1);
      expect(anchors[0].getAttribute('href')).toBe('http://127.0.0.1:9090/ui');
      expect(anchors[0].getAttribute('target')).toBe('_blank');
      expect(anchors[0].getAttribute('rel')).toBe('noopener noreferrer');
      expect(anchors[0].textContent).toBe('панель');
      expect(root.querySelector('script')).toBeNull();
      expect(root.textContent).not.toContain('alert(1)');
    });

    it('shows inline validation errors from errors prop and field.validate', () => {
      const fields: SchemaField[] = [
        {
          key: 'port',
          label: 'Порт',
          type: 'number',
          validate: (v) =>
            Number(v) >= 1 && Number(v) <= 65535
              ? true
              : 'Порт вне диапазона 1..65535',
        },
        {
          key: 'name',
          label: 'Имя',
          type: 'text',
        },
      ];

      const root = mount(
        <SchemaForm
          fields={fields}
          values={{ port: 99999, name: '' }}
          errors={{ name: 'Обязательное поле' }}
          onChange={vi.fn()}
        />,
      );

      expect(root.textContent).toContain('Порт вне диапазона 1..65535');
      expect(root.textContent).toContain('Обязательное поле');
    });

    it('masks secret [REDACTED] value with placeholder and toggles visibility with eye button', () => {
      const fields: SchemaField[] = [
        {
          key: 'token',
          label: 'Токен',
          type: 'password',
          secret: true,
        },
      ];

      const root = mount(
        <SchemaForm
          fields={fields}
          values={{ token: '[REDACTED]' }}
          onChange={vi.fn()}
        />,
      );

      const input = root.querySelector('input') as HTMLInputElement;
      expect(input.type).toBe('password');
      expect(input.value).toBe('');
      expect(input.placeholder).toContain('Сохранён');

      const eyeBtn = root.querySelector(
        '.ty-secret-toggle',
      ) as HTMLButtonElement;
      act(() => {
        eyeBtn.click();
      });
      expect(input.type).toBe('text');
    });
  });

  describe('Combobox', () => {
    it('shows all options even when value is prefilled and supports custom input', () => {
      const onChange = vi.fn();
      const root = mount(
        <Combobox
          id="test-cb"
          value="rule"
          options={[
            { value: 'rule', label: 'Rule mode' },
            { value: 'global', label: 'Global mode' },
            { value: 'direct', label: 'Direct mode' },
          ]}
          onChange={onChange}
        />,
      );
      const input = root.querySelector('#test-cb') as HTMLInputElement;
      expect(input.getAttribute('role')).toBe('combobox');
      act(() => input.focus());
      const opts = Array.from(root.querySelectorAll('[role="option"]'));
      expect(opts).toHaveLength(3);
      act(() => {
        opts[1].dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
      });
      expect(onChange).toHaveBeenCalledWith('global');
      act(() => {
        input.value = 'custom-val';
        input.dispatchEvent(new Event('input', { bubbles: true }));
      });
      expect(onChange).toHaveBeenCalledWith('custom-val');
    });
  });

  describe('DynamicList', () => {
    it('renders bordered .item cards, keeps item when outside-right or inside-right button is clicked, and removes on × click', () => {
      const onChange = vi.fn();
      const onPing = vi.fn();
      const onGear = vi.fn();

      const root = mount(
        <DynamicList
          className="tachyon-dns-speed-enabled"
          values={['1.1.1.1', '8.8.8.8']}
          onChange={onChange}
          renderItemRight={(val) => (
            <button
              type="button"
              className="gear-btn"
              onClick={() => onGear(val)}
            >
              cfg
            </button>
          )}
          renderItemOutsideRight={(val) => (
            <button
              type="button"
              className="tachyon-dns-speed-value"
              onClick={() => onPing(val)}
            >
              1.94 мс
            </button>
          )}
        />,
      );

      const items = root.querySelectorAll('.item');
      expect(items).toHaveLength(2);

      const pingBtn = items[0].querySelector(
        '.tachyon-dns-speed-value',
      ) as HTMLButtonElement;
      act(() => {
        pingBtn.click();
      });
      expect(onPing).toHaveBeenCalledWith('1.1.1.1');
      expect(onChange).not.toHaveBeenCalled();

      const gearBtn = items[0].querySelector('.gear-btn') as HTMLButtonElement;
      act(() => {
        gearBtn.click();
      });
      expect(onGear).toHaveBeenCalledWith('1.1.1.1');
      expect(onChange).not.toHaveBeenCalled();

      const removeBtn = items[0].querySelector(
        '.ty-dynlist__remove',
      ) as HTMLButtonElement;
      act(() => {
        removeBtn.click();
      });
      expect(onChange).toHaveBeenCalledWith(['8.8.8.8']);
    });

    it('validates custom entries before adding', () => {
      const onChange = vi.fn();
      const root = mount(
        <DynamicList
          values={[]}
          onChange={onChange}
          validate={(v) => (v.includes('.') ? true : 'Нужен домен или IP')}
        />,
      );

      const input = root.querySelector('input') as HTMLInputElement;
      const addBtn = root.querySelector('.ty-dynlist__add-btn') as HTMLButtonElement;

      setInputValue(input, 'invalid');
      act(() => {
        addBtn.click();
      });
      expect(onChange).not.toHaveBeenCalled();
      expect(root.textContent).toContain('Нужен домен или IP');

      setInputValue(input, '9.9.9.9');
      act(() => {
        addBtn.click();
      });
      expect(onChange).toHaveBeenCalledWith(['9.9.9.9']);
    });
  });

  describe('SearchableMultiSelect', () => {
    it('opens panel, filters choices, toggles selection, adds custom value, and displays Russian summary', () => {
      const onBeforeOpen = vi.fn();
      let current = ['eu'];

      const renderMs = () => {
        act(() => {
          render(
            <SearchableMultiSelect
              values={current}
              onChange={(next) => {
                current = next;
                renderMs();
              }}
              choices={[
                { value: 'eu', label: 'Европа', badge: 'EU' },
                { value: 'us', label: 'США', badge: 'US' },
                { value: 'jp', label: 'Япония', badge: 'JP' },
              ]}
              allowCustom
              showChips
              onBeforeOpen={onBeforeOpen}
            />,
            root,
          );
        });
      };

      const root = document.createElement('div');
      document.body.appendChild(root);
      mountedRoots.push(root);
      renderMs();

      const trigger = root.querySelector(
        '.tachyon-ms__trigger',
      ) as HTMLButtonElement;
      expect(trigger.textContent).toContain('Выбрано: 1 (Европа)');

      act(() => {
        trigger.click();
      });
      expect(onBeforeOpen).toHaveBeenCalledTimes(1);

      const search = root.querySelector(
        '.tachyon-ms__search-input',
      ) as HTMLInputElement;
      setInputValue(search, 'Япо');

      const options = root.querySelectorAll('.tachyon-ms__option');
      expect(options).toHaveLength(1);
      expect(options[0].textContent).toContain('Япония');

      act(() => {
        (options[0] as HTMLElement).click();
      });
      expect(current).toEqual(['eu', 'jp']);

      setInputValue(search, 'sg-custom');
      const customBtn = root.querySelector(
        '.tachyon-ms__custom-add-btn',
      ) as HTMLButtonElement;
      expect(customBtn).not.toBeNull();
      act(() => {
        customBtn.click();
      });
      expect(current).toEqual(['eu', 'jp', 'sg-custom']);

      expect(
        root.querySelector('.tachyon-ms__trigger')?.textContent,
      ).toContain('Выбрано: 3 (Европа, Япония, ...)');
    });
  });

  describe('ModalHost & ConfirmDialog', () => {
    it('locks body scroll while open and closes top modal on Escape', () => {
      document.body.style.overflow = 'auto';
      const root = mount(<ModalHost />);

      act(() => {
        openModal({
          id: 'base',
          title: 'Базовая',
          size: 'sm',
          content: <ModalActions>ok</ModalActions>,
        });
        openModal({
          id: 'top',
          title: 'Верхняя',
          size: 'lg',
          content: <div>Детали</div>,
        });
      });

      expect(document.body.style.overflow).toBe('hidden');
      const dialogs = root.querySelectorAll('.ty-modal');
      expect(dialogs).toHaveLength(2);
      expect(dialogs[0].classList.contains('ty-modal--compact')).toBe(true);
      expect(dialogs[1].classList.contains('ty-modal--wide')).toBe(true);

      act(() => {
        window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
      });
      expect(root.querySelectorAll('.ty-modal')).toHaveLength(1);
      expect(document.body.style.overflow).toBe('hidden');

      act(() => {
        window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
      });
      expect(root.querySelectorAll('.ty-modal')).toHaveLength(0);
      expect(document.body.style.overflow).toBe('auto');
    });

    it('resolves confirmDialog true on confirm and false on Escape', async () => {
      const root = mount(<ModalHost />);
      let firstResult: boolean | undefined;
      act(() => {
        void confirmDialog({
          title: 'Удалить?',
          message: 'Действие необратимо',
          danger: true,
        }).then((v) => {
          firstResult = v;
        });
      });

      const confirmBtn = root.querySelector(
        '.btn-danger',
      ) as HTMLButtonElement;
      act(() => {
        confirmBtn.click();
      });
      await Promise.resolve();
      expect(firstResult).toBe(true);

      let secondResult: boolean | undefined;
      act(() => {
        void confirmDialog({
          title: 'Сбросить?',
          message: 'Отмените по Esc',
        }).then((v) => {
          secondResult = v;
        });
      });
      act(() => {
        window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
      });
      await Promise.resolve();
      expect(secondResult).toBe(false);
    });
  });

  describe('Switch, Select, ToastHost, CommunityListPicker', () => {
    it('toggles Switch and changes Select value', () => {
      const onToggle = vi.fn();
      const onSelect = vi.fn();
      const root = mount(
        <div>
          <Switch checked={false} onChange={onToggle} label="Включено" />
          <Select
            value="a"
            options={[
              { value: 'a', label: 'Альфа' },
              { value: 'b', label: 'Бета' },
            ]}
            onChange={onSelect}
          />
        </div>,
      );

      const checkbox = root.querySelector('input[type="checkbox"]') as HTMLInputElement;
      act(() => {
        checkbox.click();
      });
      expect(onToggle).toHaveBeenCalledWith(true);

      const select = root.querySelector('select') as HTMLSelectElement;
      act(() => {
        select.value = 'b';
        select.dispatchEvent(new Event('change', { bubbles: true }));
      });
      expect(onSelect).toHaveBeenCalledWith('b');
    });

    it('renders and dismisses toasts in ToastHost', () => {
      const root = mount(<ToastHost />);
      act(() => {
        showToast('Сохранено', 'success', 0);
      });
      expect(root.textContent).toContain('Сохранено');
      const closeBtn = root.querySelector('.toast-close') as HTMLButtonElement;
      act(() => {
        closeBtn.click();
      });
      expect(root.querySelectorAll('.toast')).toHaveLength(0);
    });

    it('filters and toggles .trs lists in CommunityListPicker and previews via API', async () => {
      const previewSpy = vi
        .spyOn(endpoints.rulesets, 'preview')
        .mockResolvedValue({ ok: true, items: ['youtube.com'], total: 1 });
      const onChange = vi.fn();
      const root = mount(
        <div>
          <CommunityListPicker values={['ai_all']} onChange={onChange} />
          <ModalHost />
        </div>,
      );

      const search = root.querySelector(
        '.tachyon-ruleset-picker__search',
      ) as HTMLInputElement;
      setInputValue(search, 'youtube');

      const chip = root.querySelector(
        '.tachyon-ruleset-picker__chip[data-list-key="youtube"]',
      ) as HTMLButtonElement;
      expect(chip).not.toBeNull();
      act(() => {
        chip.click();
      });
      expect(onChange).toHaveBeenCalledWith(['ai_all', 'youtube']);

      const infoBtn = root.querySelector(
        '.tachyon-ruleset-picker__chip[data-list-key="youtube"] .tachyon-ruleset-picker__chip-info',
      ) as HTMLElement;
      act(() => {
        infoBtn.click();
      });
      await Promise.resolve();
      expect(previewSpy).toHaveBeenCalled();
    });

    it('covers every frozen canonical DOMAIN_LIST_OPTIONS key (166/166) and full supersets', () => {
      const catalogKeys = new Set(LIST_CATALOG.map((item) => item.key));
      expect(FROZEN_DOMAIN_LIST_KEYS).toHaveLength(166);
      const missing = FROZEN_DOMAIN_LIST_KEYS.filter((key) => !catalogKeys.has(key));
      expect(missing).toEqual([]);
      expect(COMMUNITY_LIST_SUPERSETS.ru_domains).toContain('geosite_ru');
      expect(COMMUNITY_LIST_SUPERSETS.games_all).toEqual(
        expect.arrayContaining([
          'steam',
          'ubisoft',
          'warthunder',
          'blizzard',
          'riot',
          'gog',
          'wargaming',
          'japanese_publishers',
          'minecraft',
          'rockstar',
          'survival_coop',
          'mmorpg',
          'fighting_racing',
          'chess_boardgames',
          'supercell',
          'escapefromtarkov',
          'faceit',
        ]),
      );
    });
  });

  it('Wave 3: ThemeModal day/night selects, ConfigHistoryModal masking & rollback payload, and CommandPalette runtime nodes + Active theme badge', async () => {
    expect(isSensitiveFieldName('private_key')).toBe(true);
    expect(isSensitiveFieldName('password')).toBe(true);
    expect(isSensitiveFieldName('awg_disable_cookies')).toBe(false);

    const themeEl = document.createElement('div');
    document.body.appendChild(themeEl);
    act(() => render(<ThemeModalContent />, themeEl));
    act(() => (themeEl.querySelector('[data-theme-mode-btn="system"]') as HTMLButtonElement).click());
    expect(themeEl.querySelector('[data-theme-day-select]')).not.toBeNull();
    expect(themeEl.querySelector('[data-theme-night-select]')).not.toBeNull();
    themeEl.remove();

    const listSpy = vi.spyOn(endpoints.history, 'list').mockResolvedValue({
      ok: true,
      revisions: [
        {
          id: 'rev-2',
          timestamp: 1700000000,
          source: 'save',
          status: 'failed',
          status_reason: 'health check failed',
          added: 0,
          changed: 1,
          removed: 0,
          total_changes: 3,
          truncated: 2,
          changes: [{ scope: 'settings', target: '', field: 'api_token', kind: 'changed', before: 'secret1', after: 'secret2' }],
        },
      ],
    });
    const histEl = document.createElement('div');
    document.body.appendChild(histEl);
    act(() => render(<ConfigHistoryModalContent initialTab="revisions" />, histEl));
    await act(async () => {
      for (let i = 0; i < 6; i++) await Promise.resolve();
    });
    expect(listSpy).toHaveBeenCalled();
    expect(histEl.querySelector('[data-status-reason="rev-2"]')?.textContent).toContain('health check failed');
    // Latest revision (idx === 0) auto-expands on initial load
    expect(Array.from(histEl.querySelectorAll('button')).some((b) => b.textContent?.trim() === 'Скрыть')).toBe(true);
    expect(histEl.textContent).not.toContain('secret1');
    expect(histEl.textContent).toContain('***');
    expect(histEl.textContent).toContain('2');
    histEl.remove();

    const cmdkEl = document.createElement('div');
    document.body.appendChild(cmdkEl);
    act(() =>
      render(
        <CommandPalette
          open
          onClose={() => undefined}
          navItems={[]}
          onNavigate={() => undefined}
          uiMode="simple"
          onSetUiMode={() => undefined}
          layoutWidth="compact"
          onSetLayoutWidth={() => undefined}
          runtimeState={{
            ok: true,
            sections: [
              { code: 'main', displayName: 'Main', action: 'proxy', outbounds: [{ code: 'eu-1', displayName: 'EU-NL', latency: 42, selected: true }] },
            ],
          }}
        />,
        cmdkEl,
      ),
    );
    expect(cmdkEl.textContent).toContain('EU-NL');
    expect(cmdkEl.textContent).toContain('42 ms');
    cmdkEl.remove();
  });

  it('beta.8 parity fixes: ConfigHistoryModal rollback/LKG/status/retry/diff, CommunityListPicker presets/hints/subsumed, ThemeBuilderModal live hex', async () => {
    const { ThemeBuilderModalContent } = await import('./ThemeBuilderModal');

    // 1. ThemeBuilderModal live hex update on input
    const themeRoot = mount(<ThemeBuilderModalContent />);
    const bgToken = themeRoot.querySelector('[data-theme-color-token="bg"]') as HTMLElement;
    const hexInput = bgToken.querySelector('input[type="text"]') as HTMLInputElement;
    const swatchInput = bgToken.querySelector('input[type="color"]') as HTMLInputElement;
    act(() => {
      hexInput.value = '#112233';
      hexInput.dispatchEvent(new Event('input', { bubbles: true }));
    });
    expect(swatchInput.value).toBe('#112233');

    // 2. CommunityListPicker + Базовый РФ, + Медиа, hint search, ⊂ subsumed badge
    const onListsChange = vi.fn();
    const pickerRoot = mount(<CommunityListPicker values={['ai_all', 'cdn_all']} onChange={onListsChange} />);
    const openaiChip = pickerRoot.querySelector('[data-list-key="openai"]') as HTMLButtonElement;
    if (openaiChip) {
      expect(openaiChip.querySelector('[data-subsumed-by="ai_all"]')?.textContent).toBe('⊂ ai_all');
    }
    const bunnyChip = pickerRoot.querySelector('[data-list-key="bunny"]') as HTMLButtonElement;
    if (bunnyChip) {
      expect(bunnyChip.querySelector('[data-subsumed-by="cdn_all"]')?.textContent).toBe('⊂ cdn_all');
    }
    const cfChip = pickerRoot.querySelector('[data-list-key="cloudflare"]') as HTMLButtonElement;
    if (cfChip) {
      expect(cfChip.querySelector('[data-subsumed-by="cdn_all"]')?.textContent).toBe('⊂ cdn_all');
    }
    act(() => {
      (pickerRoot.querySelector('[data-ruleset-preset="base_ru"]') as HTMLButtonElement).click();
    });
    expect(onListsChange).toHaveBeenCalledWith(
      expect.arrayContaining(['ai_all', 'russia_inside', 'youtube', 'discord', 'telegram']),
    );
    act(() => {
      (pickerRoot.querySelector('[data-ruleset-preset="media"]') as HTMLButtonElement).click();
    });
    expect(onListsChange).toHaveBeenLastCalledWith(
      expect.arrayContaining(['youtube', 'discord', 'telegram', 'meta', 'twitter', 'spotify']),
    );

    // Selected rule-set chips stay visible on default tab + category counter badge + remove button
    const onSingleChange = vi.fn();
    const singleRoot = mount(<CommunityListPicker values={['google_ai']} onChange={onSingleChange} />);
    const selectedBar = singleRoot.querySelector('[data-selected-rulesets]');
    expect(selectedBar?.textContent).toContain('Google AI (Gemini / NotebookLM)');
    const aiCatBtn = singleRoot.querySelector('[data-ruleset-cat="ai"]');
    expect(aiCatBtn?.textContent).toContain('(1)');
    act(() => {
      (singleRoot.querySelector('[data-remove-ruleset="google_ai"]') as HTMLButtonElement).click();
    });
    expect(onSingleChange).toHaveBeenCalledWith([]);

    // 3. ConfigHistoryModal: LKG guard, undo latest, checking/unverified badges, non-working rollback=before, diff empty labels, retry button
    const histListSpy = vi
      .spyOn(endpoints.history, 'list')
      .mockRejectedValueOnce(new Error('network timeout'))
      .mockResolvedValueOnce({
        ok: true,
        lkg_available: true,
        lkg_observing: false,
        active_revision_id: 'rev-c',
        revisions: [
          {
            id: 'rev-c',
            timestamp: 1730000200,
            source: 'save',
            status: 'checking',
            added: 1,
            changed: 0,
            removed: 1,
            total_changes: 2,
            truncated: 0,
            changes: [
              { scope: 'settings', target: 'settings', field: 'foo', kind: 'added', before: '', after: '1' },
              { scope: 'settings', target: 'settings', field: 'bar', kind: 'removed', before: '2', after: '' },
            ],
          },
          {
            id: 'rev-u',
            timestamp: 1730000100,
            source: 'save',
            status: 'unverified',
            added: 0,
            changed: 1,
            removed: 0,
            total_changes: 1,
            truncated: 0,
            changes: [],
          },
          {
            id: 'rev-w',
            timestamp: 1730000000,
            source: 'save',
            status: 'working',
            added: 0,
            changed: 1,
            removed: 0,
            total_changes: 1,
            truncated: 0,
            changes: [],
          },
        ],
      });

    const histRoot = mount(<ConfigHistoryModalContent initialTab="revisions" />);
    await act(async () => {
      for (let i = 0; i < 6; i++) await Promise.resolve();
    });
    const retryBtn = histRoot.querySelector('[data-history-retry-btn="1"]') as HTMLButtonElement;
    expect(retryBtn).not.toBeNull();
    await act(async () => {
      retryBtn.click();
      for (let i = 0; i < 6; i++) await Promise.resolve();
    });
    expect(histListSpy).toHaveBeenCalledTimes(2);
    expect(histRoot.querySelector('.tachyon-history-guard')?.textContent).toContain('Автоматический откат');
    expect(histRoot.querySelector('[data-undo-latest-btn="1"]')).not.toBeNull();
    expect(histRoot.textContent).toContain('Проверка');
    expect(histRoot.textContent).toContain('Не проверено');
    expect(histRoot.textContent).toContain('отсутствовало');
    expect(histRoot.textContent).toContain('удалено');
    expect(histRoot.querySelector('[data-rollback-id="rev-u"]')?.getAttribute('data-rollback-mode')).toBe('before');
    expect(histRoot.querySelector('[data-rollback-id="rev-w"]')?.getAttribute('data-rollback-mode')).toBe('after');
  });

  it('resets outer .ty-modal scrollTop/scrollLeft back to 0 on stray container scroll', () => {
    const root = mount(<ModalHost />);
    act(() => {
      openModal({
        id: 'scroll-guard-test',
        title: 'Секция: Proxy',
        content: <div>content</div>,
      });
    });
    const modal = root.querySelector('.ty-modal') as HTMLDivElement;
    expect(modal).not.toBeNull();
    modal.scrollTop = 320;
    modal.scrollLeft = 18;
    act(() => {
      modal.dispatchEvent(new Event('scroll'));
    });
    expect(modal.scrollTop).toBe(0);
    expect(modal.scrollLeft).toBe(0);
  });

  it('does not close modal on drag-select release outside dialog, closes on true backdrop click', () => {
    const root = mount(<ModalHost />);
    act(() => {
      openModal({
        id: 'backdrop-guard-test',
        title: 'Анализатор',
        content: <input data-testid="inside-input" value="example.com" />,
      });
    });
    const overlay = root.querySelector('.ty-modal-overlay') as HTMLDivElement;
    const input = root.querySelector('[data-testid="inside-input"]') as HTMLInputElement;
    expect(overlay).not.toBeNull();
    expect(input).not.toBeNull();

    // Mouse down inside modal, release/click on overlay must keep modal open.
    act(() => {
      input.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
      overlay.dispatchEvent(new MouseEvent('click', { bubbles: true }));
    });
    expect(root.querySelector('[data-modal-id="backdrop-guard-test"]')).not.toBeNull();

    // Mouse down and click directly on overlay must close modal.
    act(() => {
      overlay.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
      overlay.dispatchEvent(new MouseEvent('click', { bubbles: true }));
    });
    expect(root.querySelector('[data-modal-id="backdrop-guard-test"]')).toBeNull();
  });

  it('keeps modal padding inside header/body so scrollbar aligns with dialog edge', () => {
    const css = readFileSync(resolve(process.cwd(), 'src/styles/components.css'), 'utf8');
    const modalBlock = css.match(/\.ty-modal\s*\{([^}]*)\}/)?.[1] ?? '';
    const headerBlock = css.match(/\.ty-modal__header\s*\{([^}]*)\}/)?.[1] ?? '';
    const bodyBlock = css.match(/\.ty-modal__body\s*\{([^}]*)\}/)?.[1] ?? '';
    expect(modalBlock).toMatch(/padding:\s*0\s*;/);
    expect(headerBlock).toMatch(/padding:\s*16px\s+18px\s+12px\s*;/);
    expect(bodyBlock).toMatch(/padding:\s*14px\s+18px\s+16px\s*;/);
    const mobileBlock = css.match(/@media\s*\(max-width:\s*640px\)\s*\{([\s\S]*?)\n\}/)?.[1] ?? '';
    expect(mobileBlock).not.toMatch(/padding:\s*14px\s*;/);
    expect(mobileBlock).toMatch(/\.ty-modal__header\s*\{[^}]*padding:\s*12px\s+14px\s+10px\s*;/);
    expect(mobileBlock).toMatch(/\.ty-modal__body\s*\{[^}]*padding:\s*12px\s+14px\s+14px\s*;/);
  });

  it('SchemaForm renderSafeDescription strips script/style tags (incl. malformed closing tags) and blocks javascript: links', () => {
    const root = mount(
      <SchemaForm
        fields={[
          {
            key: 'safe_desc',
            label: 'Test',
            type: 'text',
            description:
              'Intro <script>alert(1)</script ><style>body{display:none}</style><a href="https://example.com">Docs</a> <a href="javascript:alert(2)">Bad</a> tail',
          },
        ]}
        values={{ safe_desc: '' }}
        onChange={() => {}}
      />,
    );
    expect(root.querySelector('script')).toBeNull();
    expect(root.querySelector('style')).toBeNull();
    expect(root.textContent).not.toContain('alert(1)');
    expect(root.textContent).not.toContain('display:none');
    expect(root.textContent).toContain('Intro');
    expect(root.textContent).toContain('tail');
    const links = Array.from(root.querySelectorAll('a'));
    expect(links).toHaveLength(1);
    expect(links[0].getAttribute('href')).toBe('https://example.com');
    expect(links[0].textContent).toBe('Docs');
    expect(root.textContent).toContain('Bad');
  });
});
