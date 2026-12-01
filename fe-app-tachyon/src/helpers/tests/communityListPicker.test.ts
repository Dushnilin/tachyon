import { describe, expect, it } from 'vitest';

import {
  AI_PRESET_KEYS,
  COMMUNITY_LIST_SUPERSETS,
  getSubsumedCommunityLists,
} from '../communityListPicker';

describe('getSubsumedCommunityLists', () => {
  it('returns empty map when no superset lists are selected', () => {
    const result = getSubsumedCommunityLists(['youtube', 'discord', 'openai']);
    expect(result.size).toBe(0);
  });

  it('does not subsume lists that only partially overlap russia_inside', () => {
    const result = getSubsumedCommunityLists(['russia_inside']);
    // geoblock, block, hdrezka, anime, news and xai contain domains absent
    // from russia_inside.trs, so selecting it must not disable them
    expect(result.size).toBe(0);
  });

  it('marks openai, anthropic, and xai as subsumed when ai_all is selected, but not google_ai', () => {
    const result = getSubsumedCommunityLists(['ai_all']);
    expect(result.get('openai')).toEqual(['ai_all']);
    expect(result.get('anthropic')).toEqual(['ai_all']);
    expect(result.get('xai')).toEqual(['ai_all']);
    expect(result.has('google_ai')).toBe(false);
  });

  it('returns every covering parent only for children that are really covered', () => {
    const result = getSubsumedCommunityLists(['ai_all', 'twitch']);
    expect(result.get('xai')).toEqual(['ai_all']);
    expect(result.get('twitch_ads')).toEqual(['twitch']);
  });

  it('marks geosite_ru but not ru_only_inside when ru_domains is selected', () => {
    const result = getSubsumedCommunityLists(['ru_domains']);
    expect(result.get('geosite_ru')).toEqual(['ru_domains']);
    // ru_only_inside has domains absent from ru_domains (e.g. showip.net)
    expect(result.has('ru_only_inside')).toBe(false);
    expect(COMMUNITY_LIST_SUPERSETS.twitch).toEqual(['twitch_ads']);
    expect(COMMUNITY_LIST_SUPERSETS.ru_blocked_all).toEqual(['antifilter']);
  });

  it('keeps whatsapp selectable when meta is selected', () => {
    // meta.trs has no WhatsApp domains: whatsapp.com, wa.me and the rest ship separately
    expect(COMMUNITY_LIST_SUPERSETS.meta).toBeUndefined();
    expect(getSubsumedCommunityLists(['meta']).has('whatsapp')).toBe(false);
  });

  it('still blocks children whose rules really are covered by the parent', () => {
    expect(getSubsumedCommunityLists(['twitch']).get('twitch_ads')).toEqual([
      'twitch',
    ]);
    expect(
      getSubsumedCommunityLists(['ru_blocked_all']).get('antifilter'),
    ).toEqual(['ru_blocked_all']);
  });

  it('includes google_services alongside ai_all and google_ai in AI preset and covers kimi/qwen under ai_all', () => {
    expect([...AI_PRESET_KEYS]).toEqual([
      'ai_all',
      'google_ai',
      'google_services',
    ]);
    const result = getSubsumedCommunityLists([...AI_PRESET_KEYS]);
    expect(result.get('kimi')).toEqual(['ai_all']);
    expect(result.get('qwen')).toEqual(['ai_all']);
    expect(result.has('google_services')).toBe(false);
    expect(result.has('google_ai')).toBe(false);
  });
});
