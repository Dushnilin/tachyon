import { describe, expect, it } from 'vitest';
import en from './en.json';
import ru from './ru.json';
import { setLocale, t } from './index';

describe('i18n dictionaries', () => {
  it('keeps identical key sets between en.json and ru.json', () => {
    const enKeys = Object.keys(en).sort();
    const ruKeys = Object.keys(ru).sort();
    expect(ruKeys).toEqual(enKeys);
  });

  it('interpolates parameters and switches locales', () => {
    setLocale('en');
    expect(t('update.banner', { items: 'Tachyon 2.1.0' })).toBe(
      'Update available: Tachyon 2.1.0',
    );
    setLocale('ru');
    expect(t('update.banner', { items: 'Tachyon 2.1.0' })).toBe(
      'Доступно обновление: Tachyon 2.1.0',
    );
  });
});
