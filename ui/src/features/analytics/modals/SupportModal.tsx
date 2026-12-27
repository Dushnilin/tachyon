import { useState } from 'preact/hooks';
import { IconCheck, IconCopy, IconExternalLink, IconSparkles } from '../../../components/Icons';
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
  { name: 'Ethereum', badge: 'ETH / ERC-20', icon: 'Ξ', accent: '#0a84ff', address: '0x6CB7a4547eD62EF64990D5C6B5D9fdA58EB223E6' },
  { name: 'TON', badge: 'TON', icon: '◆', accent: '#0ea5e9', address: 'UQDPhLRjMz5KltDLACAT3YXXHDVEtIDOHky2i33ZIOtsMEoR' },
  { name: 'Solana', badge: 'SOL', icon: '◎', accent: '#10b981', address: '3csTGaNeU9KjhCKHEKAU3XLS5UfVjEeBVhXihpsETZwh' },
];

const BOOSTY_URL = 'https://boosty.to/tachyon';
const OZON_SBP_URL = 'https://finance.ozon.ru/apps/sbp/ozonbankpay/019af2ed-d158-77a9-a698-2805a5e61be5';
const CLOUDTIPS_URL = 'https://pay.cloudtips.ru/p/449c5ef9';

function SupportModalContent({ modalId }: { modalId: string }) {
  const [copiedId, setCopiedId] = useState<string | null>(null);

  const handleCopy = async (badge: string, address: string) => {
    const ok = await copyText(address);
    if (ok) {
      setCopiedId(badge);
      showToast(tr('Адрес скопирован', 'Address copied'), 'success');
      setTimeout(() => {
        setCopiedId((cur) => (cur === badge ? null : cur));
      }, 1800);
    } else {
      showToast(tr('Не удалось скопировать', 'Copy failed'), 'error');
    }
  };

  return (
    <div class="ty-stack" style={{ gap: '12px' }}>
      <div class="tachyon-health-card" style={{ justifyContent: 'flex-start', gap: '12px', padding: '12px 14px' }}>
        <IconSparkles size={18} />
        <p style={{ margin: 0, fontSize: '13px', lineHeight: 1.5 }}>
          {tr(
            'Если Tachyon помогает в ежедневной работе сети, вы можете поддержать дальнейшее развитие проекта.',
            'If Tachyon powers your daily networking, consider supporting ongoing development.',
          )}
        </p>
      </div>

      <div class="ty-support-grid">
        <div class="ty-support-card">
          <div>
            <div style={{ fontWeight: 600, fontSize: '14px' }}>Boosty</div>
            <div class="ty-muted" style={{ fontSize: '12px', marginTop: '2px' }}>
              {tr('Подписки и разовые донаты', 'Subscriptions and one-time donations')}
            </div>
          </div>
          <button type="button" class="btn btn-primary btn-sm" onClick={() => window.open(BOOSTY_URL, '_blank', 'noopener,noreferrer')}>
            <IconExternalLink size={12} />
            {tr('Открыть Boosty', 'Support on Boosty')}
          </button>
        </div>

        <div class="ty-support-card">
          <div>
            <div style={{ fontWeight: 600, fontSize: '14px' }}>{tr('СБП (Ozon Банк)', 'SBP (Ozon Bank)')}</div>
            <div class="ty-muted" style={{ fontSize: '12px', marginTop: '2px' }}>
              {tr('Мгновенный перевод по СБП без комиссии', 'Instant SBP transfer without fees')}
            </div>
          </div>
          <button type="button" class="btn btn-sm" onClick={() => window.open(OZON_SBP_URL, '_blank', 'noopener,noreferrer')}>
            <IconExternalLink size={12} />
            {tr('Открыть СБП', 'Support via SBP')}
          </button>
        </div>

        <div class="ty-support-card">
          <div>
            <div style={{ fontWeight: 600, fontSize: '14px' }}>{tr('Карты РФ / СБП', 'Cards / SBP')}</div>
            <div class="ty-muted" style={{ fontSize: '12px', marginTop: '2px' }}>
              {tr('Быстрый перевод через CloudTips', 'Quick donation via CloudTips')}
            </div>
          </div>
          <button type="button" class="btn btn-sm" onClick={() => window.open(CLOUDTIPS_URL, '_blank', 'noopener,noreferrer')}>
            <IconExternalLink size={12} />
            {tr('Открыть CloudTips', 'Support on CloudTips')}
          </button>
        </div>
      </div>

      <div class="card ty-stack" style={{ gap: '10px' }}>
        <b style={{ fontSize: '12.5px' }}>{tr('Криптовалюты', 'Cryptocurrency')}</b>
        <div class="ty-support-crypto-grid">
          {CRYPTO_LIST.map((item) => {
            const isCopied = copiedId === item.badge;
            return (
              <div key={item.badge} class="ty-support-card" style={{ gap: '8px' }}>
                <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: '8px' }}>
                  <div style={{ display: 'flex', alignItems: 'center', gap: '8px', minWidth: 0 }}>
                    <span style={{ fontWeight: 700, fontSize: '14px', color: item.accent }}>{item.icon}</span>
                    <div>
                      <div style={{ fontWeight: 600, fontSize: '13px', lineHeight: 1.2 }}>{item.name}</div>
                      <div class="ty-muted" style={{ fontSize: '10.5px' }}>{item.badge}</div>
                    </div>
                  </div>
                  <button type="button" class={`btn btn-sm${isCopied ? ' btn-primary' : ''}`} onClick={() => void handleCopy(item.badge, item.address)}>
                    {isCopied ? <IconCheck size={12} /> : <IconCopy size={12} />}
                    {isCopied ? tr('Скопировано!', 'Copied!') : tr('Копировать', 'Copy')}
                  </button>
                </div>
                <code class="ty-support-code" title={item.address} onClick={() => void handleCopy(item.badge, item.address)}>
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
