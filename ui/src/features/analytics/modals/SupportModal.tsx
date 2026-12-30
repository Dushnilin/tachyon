import { useState } from 'preact/hooks';
import { IconCheck, IconCopy, IconExternalLink } from '../../../components/Icons';
import { ModalActions } from '../../../components/Modal';
import { tr } from '../../../i18n';
import { closeModal, openModal } from '../../../store/modalStore';
import { showToast } from '../../../store/toastStore';
import { copyText } from '../helpers';

interface CryptoTile {
  name: string;
  badge: string;
  icon: string;
  accent: string;
  address: string;
}

const CRYPTO_LIST: CryptoTile[] = [
  { name: 'Bitcoin', badge: 'BTC', icon: '₿', accent: '#f59e0b', address: 'bc1q9ehdv7y9g948jejyflkq7xmau3tytgunxgh35h' },
  { name: 'Ethereum', badge: 'ETH / ERC-20', icon: 'Ξ', accent: '#60a5fa', address: '0x6CB7a4547eD62EF64990D5C6B5D9fdA58EB223E6' },
  { name: 'TON', badge: 'TON', icon: '◆', accent: '#38bdf8', address: 'UQDPhLRjMz5KltDLACAT3YXXHDVEtIDOHky2i33ZIOtsMEoR' },
  { name: 'Solana', badge: 'SOL', icon: '◎', accent: '#34d399', address: '3csTGaNeU9KjhCKHEKAU3XLS5UfVjEeBVhXihpsETZwh' },
];

const DIRECT_METHODS: Array<{
  titleRu: string;
  titleEn: string;
  descRu: string;
  descEn: string;
  ctaRu: string;
  ctaEn: string;
  url: string;
  primary?: boolean;
}> = [
  {
    titleRu: 'Boosty',
    titleEn: 'Boosty',
    descRu: 'Ежемесячная подписка или разовый донат',
    descEn: 'Monthly subscription or one-time donation',
    ctaRu: 'Открыть Boosty',
    ctaEn: 'Open Boosty',
    url: 'https://boosty.to/tachyon',
    primary: true,
  },
  {
    titleRu: 'СБП (Ozon Банк)',
    titleEn: 'SBP (Ozon Bank)',
    descRu: 'Мгновенный перевод по СБП без комиссии',
    descEn: 'Instant SBP transfer without fees',
    ctaRu: 'Перевести по СБП',
    ctaEn: 'Transfer via SBP',
    url: 'https://finance.ozon.ru/apps/sbp/ozonbankpay/019af2ed-d158-77a9-a698-2805a5e61be5',
  },
  {
    titleRu: 'Карты РФ / СБП',
    titleEn: 'Cards / SBP',
    descRu: 'Быстрая поддержка через CloudTips',
    descEn: 'Quick donation via CloudTips',
    ctaRu: 'Открыть CloudTips',
    ctaEn: 'Open CloudTips',
    url: 'https://pay.cloudtips.ru/p/449c5ef9',
  },
];

function SupportModalContent({ modalId }: { modalId: string }) {
  const [copiedId, setCopiedId] = useState<string | null>(null);

  const handleCopy = async (badge: string, address: string) => {
    const ok = await copyText(address);
    if (ok) {
      setCopiedId(badge);
      showToast(tr('Адрес скопирован', 'Address copied'), 'success');
      window.setTimeout(() => {
        setCopiedId((cur) => (cur === badge ? null : cur));
      }, 1800);
    } else {
      showToast(tr('Не удалось скопировать адрес', 'Failed to copy address'), 'error');
    }
  };

  return (
    <div class="ty-support">
      <p class="ty-support__lead">
        {tr(
          'Tachyon — открытый и бесплатный проект. Поддержка помогает оплачивать тестовые серверы и ускорять релизы.',
          'Tachyon is free and open-source. Support funds test servers and faster releases.',
        )}
      </p>

      <div class="ty-support-grid">
        {DIRECT_METHODS.map((m) => (
          <div key={m.url} class={`ty-support-card${m.primary ? ' is-primary' : ''}`}>
            <div class="ty-support-card__body">
              <div class="ty-support-card__title">{tr(m.titleRu, m.titleEn)}</div>
              <div class="ty-support-card__desc">{tr(m.descRu, m.descEn)}</div>
            </div>
            <button
              type="button"
              class={`btn btn-sm${m.primary ? ' btn-primary' : ''}`}
              onClick={() => window.open(m.url, '_blank', 'noopener,noreferrer')}
            >
              <IconExternalLink size={12} />
              <span>{tr(m.ctaRu, m.ctaEn)}</span>
            </button>
          </div>
        ))}
      </div>

      <div class="ty-support-section">
        <div class="ty-support-section__head">
          <span class="tachyon_diag-caption">{tr('Криптовалюты', 'Cryptocurrency')}</span>
          <span class="ty-muted">{tr('Нажмите на адрес, чтобы скопировать', 'Click an address to copy')}</span>
        </div>
        <div class="ty-support-crypto-grid">
          {CRYPTO_LIST.map((item) => {
            const isCopied = copiedId === item.badge;
            return (
              <div key={item.badge} class={`ty-support-card ty-support-card--crypto${isCopied ? ' is-copied' : ''}`}>
                <div class="ty-support-crypto__top">
                  <div class="ty-support-crypto__id">
                    <span class="ty-support-crypto__glyph" style={{ color: item.accent }}>{item.icon}</span>
                    <div>
                      <div class="ty-support-card__title">{item.name}</div>
                      <div class="ty-support-crypto__net">{item.badge}</div>
                    </div>
                  </div>
                  <button
                    type="button"
                    class={`btn btn-sm${isCopied ? ' btn-primary' : ''}`}
                    onClick={() => void handleCopy(item.badge, item.address)}
                  >
                    {isCopied ? <IconCheck size={12} /> : <IconCopy size={12} />}
                    <span>{isCopied ? tr('Скопировано', 'Copied') : tr('Копировать', 'Copy')}</span>
                  </button>
                </div>
                <code
                  class="ty-support-code"
                  title={item.address}
                  onClick={() => void handleCopy(item.badge, item.address)}
                >
                  {item.address}
                </code>
              </div>
            );
          })}
        </div>
      </div>

      <ModalActions>
        <button type="button" class="btn" onClick={() => closeModal(modalId)}>
          {tr('Закрыть', 'Close')}
        </button>
      </ModalActions>
    </div>
  );
}

export function openSupportModal(): void {
  const modalId = 'diag-support-donations';
  openModal({
    id: modalId,
    title: tr('Поддержать разработку', 'Support Development'),
    size: 'lg',
    content: <SupportModalContent modalId={modalId} />,
  });
}
