import { Badge } from '../components/Badge';
import { Card } from '../components/Card';
import { t, type TranslationKey } from '../i18n';

export function PlaceholderPage({
  titleKey,
  legacyHref,
}: {
  titleKey: TranslationKey;
  legacyHref: string;
}) {
  return (
    <Card
      title={t(titleKey)}
      subtitle={t('page.placeholder.title')}
      actions={<Badge tone="accent">{t('app.edition.' + __TACHYON_EDITION__ as TranslationKey)}</Badge>}
    >
      <p style={{ margin: '0 0 12px', color: 'var(--ty-text-2)' }}>
        {t('page.placeholder.body')}
      </p>
      <a href={legacyHref}>{t('page.placeholder.openLegacy')} →</a>
    </Card>
  );
}
