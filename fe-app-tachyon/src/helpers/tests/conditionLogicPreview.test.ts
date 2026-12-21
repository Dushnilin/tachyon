import { describe, expect, it } from 'vitest';
import {
  buildConditionLogicPreview,
  hasSourceConditionCriteria,
} from '../conditionLogicPreview';

describe('buildConditionLogicPreview', () => {
  const conditionsById = {
    iot_devices: {
      name: 'IoT Devices',
      enabled: '1',
      source_ip_cidr: ['192.168.1.50/32'],
    },
    streaming_apps: {
      name: 'Streaming Apps',
      enabled: '1',
      community_lists: ['youtube', 'netflix'],
    },
    custom_domains: {
      name: 'Custom Domains',
      enabled: '1',
      user_domains: ['example.com'],
    },
  };

  it('shows AND logic and warns when source + destination conditions are combined with AND', () => {
    const res = buildConditionLogicPreview({
      conditionRefs: ['iot_devices', 'streaming_apps'],
      conditionOperator: 'and',
      conditionsById,
    });

    expect(res.visible).toBe(true);
    expect(res.mode).toBe('and');
    expect(res.compiledPreview).toBe('IoT Devices AND Streaming Apps');
    expect(res.hasSourceCondition).toBe(true);
    expect(res.hasDestinationCondition).toBe(true);
    expect(res.showAndSourceDestWarning).toBe(true);
  });

  it('shows OR logic and does not warn when source + destination conditions use OR', () => {
    const res = buildConditionLogicPreview({
      conditionRefs: ['iot_devices', 'streaming_apps'],
      conditionOperator: 'or',
      conditionsById,
    });

    expect(res.visible).toBe(true);
    expect(res.mode).toBe('or');
    expect(res.compiledPreview).toBe('IoT Devices OR Streaming Apps');
    expect(res.showAndSourceDestWarning).toBe(false);
  });

  it('does not warn when two destination conditions are combined with AND', () => {
    const res = buildConditionLogicPreview({
      conditionRefs: ['streaming_apps', 'custom_domains'],
      conditionOperator: 'and',
      conditionsById,
    });

    expect(res.visible).toBe(true);
    expect(res.mode).toBe('and');
    expect(res.hasSourceCondition).toBe(false);
    expect(res.hasDestinationCondition).toBe(true);
    expect(res.showAndSourceDestWarning).toBe(false);
  });

  it('#804: defaults conditionOperator to OR and shows preview for single active pool condition', () => {
    const twoRes = buildConditionLogicPreview({
      conditionRefs: ['streaming_apps', 'custom_domains'],
      conditionsById,
    });
    expect(twoRes.visible).toBe(true);
    expect(twoRes.mode).toBe('or');
    expect(twoRes.compiledPreview).toBe('Streaming Apps OR Custom Domains');

    const singleRes = buildConditionLogicPreview({
      conditionRefs: ['streaming_apps'],
      conditionsById,
    });
    expect(singleRes.visible).toBe(true);
    expect(singleRes.mode).toBe('single');
    expect(singleRes.compiledPreview).toBe('Streaming Apps');
  });

  it('treats source_policies as source condition criteria', () => {
    expect(hasSourceConditionCriteria({ source_policies: ['Policy1'] })).toBe(
      true,
    );
    expect(hasSourceConditionCriteria({ source_policies: [] })).toBe(false);
  });
});
