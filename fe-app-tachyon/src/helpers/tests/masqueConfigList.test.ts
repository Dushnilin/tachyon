import { describe, expect, it } from 'vitest';
import {
  applyMasqueBatchImportToSource,
  buildMasqueEntryFromScalarFields,
  computeMasqueNodeRenames,
  dedupeMasqueEntries,
  deriveMasqueNodeNameFromFilename,
  extractMasqueEntries,
  extractMasqueNodeNames,
  extractPortFromWarpScoutFilename,
  formatMasqueImportSummary,
  getMasqueEntryDedupKey,
  importUsqueFilesBatch,
  isValidMasquePrivateKeyB64,
  isValidMasquePublicKeyB64,
  parseStoredMasqueEntry,
  parseUsqueJsonToMasqueEntry,
  removeMasqueEntryAt,
  rewriteMasqueBalancerSettingsJson,
  rewriteMasqueDomainRules,
  rewriteMasqueNodeRef,
  serializeMasqueEntry,
  updateMasqueEntryAt,
} from '../masqueConfigList';

// Ephemeral synthetic EC test keys generated offline with OpenSSL purely for unit tests.
const SYNTH_P256_SEC1_PRIV_1 =
  'MHcCAQEEIOd1qcwKASKZvJb1uDMVnmaIysWqdGoALfrCSnbKcuDIoAoGCCqGSM49AwEHoUQDQgAE2GhRYmZqGqYy6FMv1Lm8GFLFFP3wiGLd81r8+JguIDITzOL293GUkdrLQdBAdu43GY89iH40I/Me72aCh8GKQw==';
const SYNTH_P256_SPKI_PUB_1 =
  'MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAE2GhRYmZqGqYy6FMv1Lm8GFLFFP3wiGLd81r8+JguIDITzOL293GUkdrLQdBAdu43GY89iH40I/Me72aCh8GKQw==';
const SYNTH_P256_SEC1_PRIV_2 =
  'MHcCAQEEIMNOrLCYlFD7TROC2drDrarmI6DnrLDCzqJJ7zYlIBGcoAoGCCqGSM49AwEHoUQDQgAEY2H4RoLQA0qtqxrrSYcx8OqFI6wpLm2ecrC/zRzftjh/tzMatJ3j8IcQ73OgGlz0/sxZIfAonBZ2FvKGDZwpxA==';
const SYNTH_P256_SPKI_PUB_2 =
  'MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEY2H4RoLQA0qtqxrrSYcx8OqFI6wpLm2ecrC/zRzftjh/tzMatJ3j8IcQ73OgGlz0/sxZIfAonBZ2FvKGDZwpxA==';
const SYNTH_P256_PKCS8_PRIV_1 =
  'MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQg53WpzAoBIpm8lvW4MxWeZojKxap0agAt+sJKdspy4MihRANCAATYaFFiZmoapjLoUy/UubwYUsUU/fCIYt3zWvz4mC4gMhPM4vb3cZSR2stB0EB27jcZjz2IfjQj8x7vZoKHwYpD';
const SYNTH_P256_RAW_PUB_1 =
  'BNhoUWJmahqmMuhTL9S5vBhSxRT98Ihi3fNa/PiYLiAyE8zi9vdxlJHay0HQQHbuNxmPPYh+NCPzHu9mgofBikM=';
const SYNTH_P384_SEC1_PRIV =
  'MIGkAgEBBDDhhWXezBmhDNlQ+1VdtTm15BiFvrVYhPFMpOiyBLSC4pJEYxCbe0kB1cjUNK1KHcWgBwYFK4EEACKhZANiAAQ5ge5HhKuOnx7pgtP4bdKHNQ6xlYu9psY9J7XAyHZvYBeOjxseK/kSuHM6LNGdX02gvVo5qo2dwIsHigH7gg+/LpOsPfMPhi1IXNTPG8i4+pzT4b47O1dpoJOGYOR34c0=';
const SYNTH_P384_SPKI_PUB =
  'MHYwEAYHKoZIzj0CAQYFK4EEACIDYgAEOYHuR4Srjp8e6YLT+G3ShzUOsZWLvabGPSe1wMh2b2AXjo8bHiv5ErhzOizRnV9NoL1aOaqNncCLB4oB+4IPvy6TrD3zD4YtSFzUzxvIuPqc0+G+OztXaaCThmDkd+HN';

const SYNTH_KEYS = [
  { priv: SYNTH_P256_SEC1_PRIV_1, pub: SYNTH_P256_SPKI_PUB_1 },
  { priv: SYNTH_P256_SEC1_PRIV_2, pub: SYNTH_P256_SPKI_PUB_2 },
  { priv: SYNTH_P384_SEC1_PRIV, pub: SYNTH_P384_SPKI_PUB },
];

function makeSyntheticUsqueJson(
  overrides: Record<string, unknown> = {},
): string {
  const base: Record<string, unknown> = {
    private_key: SYNTH_P256_SEC1_PRIV_1,
    endpoint_v4: '162.159.198.1',
    endpoint_pub_key: `-----BEGIN PUBLIC KEY-----\n${SYNTH_P256_SPKI_PUB_1}\n-----END PUBLIC KEY-----`,
    ipv4: '172.16.0.2',
    ipv6: '2606:4700:110::2',
    mtu: 1280,
    sni: 'www.apple.com',
    access_token: 'SYNTHETIC_WARP_ACCESS_TOKEN_SECRET',
    id: 'synthetic-device-id',
    license: 'SYNTHETIC_LICENSE_KEY',
    ...overrides,
  };
  return JSON.stringify(base);
}

const tr = (ru: string, en: string) => en || ru;

describe('masqueConfigList', () => {
  it('isolates malformed JSON field types from the rest of the batch', () => {
    const result = importUsqueFilesBatch({
      currentEntries: [],
      files: [
        {
          fileName: 'bad.json',
          content: makeSyntheticUsqueJson({ uri: { toString: null } }),
        },
        { fileName: 'good.json', content: makeSyntheticUsqueJson() },
      ],
    });
    expect(result.addedCount).toBe(1);
    expect(result.failures).toMatchObject([
      { fileName: 'bad.json', errorCode: 'invalid_object' },
    ]);
  });

  it('rejects EC scalars outside the curve order and public points off the curve', () => {
    const privateDer = Uint8Array.from(atob(SYNTH_P256_SEC1_PRIV_1), (c) =>
      c.charCodeAt(0),
    );
    privateDer.fill(0xff, 7, 39);
    const publicDer = Uint8Array.from(atob(SYNTH_P256_SPKI_PUB_1), (c) =>
      c.charCodeAt(0),
    );
    publicDer.fill(0, publicDer.length - 64);
    expect(
      isValidMasquePrivateKeyB64(btoa(String.fromCharCode(...privateDer))),
    ).toBe(false);
    expect(
      isValidMasquePublicKeyB64(btoa(String.fromCharCode(...publicDer))),
    ).toBe(false);
  });

  it('imports a single valid usque JSON with PEM stripping and CIDR normalization', () => {
    const parsed = parseUsqueJsonToMasqueEntry(
      makeSyntheticUsqueJson({ endpoint_v4: '162.159.198.1:2408' }),
      'usque-main.json',
    );
    expect(parsed.ok).toBe(true);
    if (!parsed.ok) return;
    expect(parsed.entry.name).toBe('usque-main');
    expect(parsed.entry.server).toBe('162.159.198.1');
    expect(parsed.entry.server_port).toBe(2408);
    expect(parsed.entry.public_key).toBe(SYNTH_P256_SPKI_PUB_1);
    expect(parsed.entry.ip).toBe('172.16.0.2/32');
    expect(parsed.entry.ipv6).toBe('2606:4700:110::2/128');
    expect(parsed.entry.sni).toBe('www.apple.com');

    // Registration-only secrets must never be persisted into masque_configs
    const serialized = serializeMasqueEntry(parsed.entry);
    expect(serialized).not.toContain('SYNTHETIC_WARP_ACCESS_TOKEN_SECRET');
    expect(serialized).not.toContain('SYNTHETIC_LICENSE_KEY');
    expect(serialized).not.toContain('synthetic-device-id');
  });

  it.each([2, 5, 10, 20])(
    'imports batch of %i valid WarpScout usque JSON files as independent nodes',
    (count) => {
      const files = Array.from({ length: count }, (_, idx) => {
        const ip = `162.159.198.${1 + (idx % 20)}`;
        const port = 4400 + idx;
        const kp = SYNTH_KEYS[idx % SYNTH_KEYS.length];
        return {
          fileName: `warp-AMS-masque-${ip}-${port}.json`,
          content: makeSyntheticUsqueJson({
            endpoint_v4: ip, // port omitted inside JSON
            private_key: kp.priv,
            endpoint_pub_key: kp.pub,
          }),
        };
      });

      const res = importUsqueFilesBatch({ currentEntries: [], files });
      expect(res.addedCount).toBe(count);
      expect(res.duplicateCount).toBe(0);
      expect(res.failures).toEqual([]);
      expect(res.nextEntries).toHaveLength(count);

      res.nextEntries.forEach((raw, idx) => {
        const stored = parseStoredMasqueEntry(raw, idx);
        expect(stored).not.toBeNull();
        expect(stored?.server_port).toBe(4400 + idx);
        expect(stored?.name).toBe(
          `warp-AMS-masque-162.159.198.${1 + (idx % 20)}-${4400 + idx}`,
        );
      });
    },
  );

  it('keeps valid files when mixed with malformed JSON and never leaks secrets in errors', () => {
    const secretPriv = 'SUPER_SECRET_PRIVATE_KEY_DO_NOT_LEAK';
    const secretTok = 'SUPER_SECRET_WARP_TOKEN_DO_NOT_LEAK';
    const files = [
      {
        fileName: 'warp-AMS-masque-162.159.198.1-4443.json',
        content: makeSyntheticUsqueJson({ endpoint_v4: '162.159.198.1' }),
      },
      {
        fileName: 'broken-syntax.json',
        content: `{"private_key":"${secretPriv}","access_token":"${secretTok}"`,
      },
      {
        fileName: 'missing-key.json',
        content: JSON.stringify({
          endpoint_v4: '162.159.198.2:443',
          access_token: secretTok,
        }),
      },
      {
        fileName: 'bad-port.json',
        content: makeSyntheticUsqueJson({
          endpoint_v4: '162.159.198.3:99999',
          private_key: secretPriv,
        }),
      },
      {
        fileName: 'not-object.json',
        content: '["array"]',
      },
      {
        fileName: 'warp-FRA-masque-162.159.198.4-8443.json',
        content: makeSyntheticUsqueJson({ endpoint_v4: '162.159.198.4' }),
      },
    ];

    const res = importUsqueFilesBatch({ currentEntries: [], files });
    expect(res.addedCount).toBe(2);
    expect(res.nextEntries).toHaveLength(2);
    expect(res.failures.map((f) => f.fileName)).toEqual([
      'broken-syntax.json',
      'missing-key.json',
      'bad-port.json',
      'not-object.json',
    ]);

    const summary = formatMasqueImportSummary(res, tr);
    expect(summary.level).toBe('warning');
    const serializedSummary = JSON.stringify(summary);
    expect(serializedSummary).not.toContain(secretPriv);
    expect(serializedSummary).not.toContain(secretTok);
  });

  it('generates unique names for files with identical filenames', () => {
    const res = importUsqueFilesBatch({
      currentEntries: [],
      files: [
        {
          fileName: '/tmp/folder-a/config.json',
          content: makeSyntheticUsqueJson({ endpoint_v4: '162.159.198.1:443' }),
        },
        {
          fileName: '/tmp/folder-b/config.json',
          content: makeSyntheticUsqueJson({ endpoint_v4: '162.159.198.2:443' }),
        },
        {
          fileName: 'C:\\warp\\CONFIG.json',
          content: makeSyntheticUsqueJson({ endpoint_v4: '162.159.198.3:443' }),
        },
      ],
    });
    expect(res.addedCount).toBe(3);
    const names = res.nextEntries.map(
      (raw, i) => parseStoredMasqueEntry(raw, i)?.name,
    );
    expect(names).toEqual(['config', 'config (2)', 'CONFIG (3)']);
  });

  it('deduplicates identical configurations within a batch and on re-import', () => {
    const contentA = makeSyntheticUsqueJson({
      endpoint_v4: '162.159.198.1:4443',
    });
    const first = importUsqueFilesBatch({
      currentEntries: [],
      files: [
        { fileName: 'warp-a.json', content: contentA },
        { fileName: 'warp-a-copy.json', content: contentA },
      ],
    });
    expect(first.addedCount).toBe(1);
    expect(first.duplicateCount).toBe(1);

    const second = importUsqueFilesBatch({
      currentEntries: first.nextEntries,
      files: [{ fileName: 'warp-a-reimport.json', content: contentA }],
    });
    expect(second.addedCount).toBe(0);
    expect(second.duplicateCount).toBe(1);
    expect(second.nextEntries).toHaveLength(1);
  });

  it('keeps configs with identical WARP credentials when endpoint or port differs', () => {
    const sharedCreds = {
      private_key: SYNTH_P256_SEC1_PRIV_1,
      endpoint_pub_key: SYNTH_P256_SPKI_PUB_1,
      ipv4: '172.16.0.2',
      ipv6: '2606:4700:110::2',
    };
    const res = importUsqueFilesBatch({
      currentEntries: [],
      files: [
        {
          fileName: 'warp-AMS-masque-162.159.198.1-4443.json',
          content: makeSyntheticUsqueJson({
            ...sharedCreds,
            endpoint_v4: '162.159.198.1',
          }),
        },
        {
          fileName: 'warp-AMS-masque-162.159.198.1-8443.json',
          content: makeSyntheticUsqueJson({
            ...sharedCreds,
            endpoint_v4: '162.159.198.1',
          }),
        },
        {
          fileName: 'warp-FRA-masque-162.159.198.2-4443.json',
          content: makeSyntheticUsqueJson({
            ...sharedCreds,
            endpoint_v4: '162.159.198.2',
          }),
        },
      ],
    });
    expect(res.addedCount).toBe(3);
    expect(res.duplicateCount).toBe(0);
    const parsed = res.nextEntries.map((r, i) => parseStoredMasqueEntry(r, i)!);
    expect(parsed.map((p) => `${p.server}:${p.server_port}`)).toEqual([
      '162.159.198.1:4443',
      '162.159.198.1:8443',
      '162.159.198.2:4443',
    ]);
    expect(new Set(parsed.map((p) => getMasqueEntryDedupKey(p))).size).toBe(3);
  });

  it('extracts port from WarpScout filenames without overriding explicit JSON values', () => {
    expect(
      extractPortFromWarpScoutFilename(
        'warp-AMS-masque-162.159.198.1-4443.json',
        '162.159.198.1',
      ),
    ).toBe(4443);
    expect(
      extractPortFromWarpScoutFilename(
        'warp-FRA-masque-h2-162.159.198.2-8443 (1).json',
        '162.159.198.2',
      ),
    ).toBe(8443);
    expect(
      extractPortFromWarpScoutFilename(
        'warp-AMS-masque-[2606:4700:102::1]-2408.json',
        '2606:4700:102::1',
      ),
    ).toBe(2408);

    // Explicit endpoint port inside JSON must win over filename port
    const explicitEpPort = parseUsqueJsonToMasqueEntry(
      makeSyntheticUsqueJson({ endpoint_v4: '162.159.198.1:2408' }),
      'warp-AMS-masque-162.159.198.1-4443.json',
    );
    expect(explicitEpPort.ok && explicitEpPort.entry.server_port).toBe(2408);

    // Explicit server_port field inside JSON must win over filename port
    const explicitJsonPort = parseUsqueJsonToMasqueEntry(
      makeSyntheticUsqueJson({
        endpoint_v4: '162.159.198.1',
        server_port: 8880,
      }),
      'warp-AMS-masque-162.159.198.1-4443.json',
    );
    expect(explicitJsonPort.ok && explicitJsonPort.entry.server_port).toBe(
      8880,
    );
  });

  it('defaults to port 443 for non-WarpScout filenames without port', () => {
    for (const fname of [
      'config.json',
      'usque-2.json',
      'my-masque-2026.json',
      'warp-AMS-masque.json',
      'warp-AMS-masque-162.159.198.1-99999.json',
    ]) {
      expect(
        extractPortFromWarpScoutFilename(fname, '162.159.198.1'),
      ).toBeNull();
      const parsed = parseUsqueJsonToMasqueEntry(
        makeSyntheticUsqueJson({ endpoint_v4: '162.159.198.1' }),
        fname,
      );
      expect(parsed.ok && parsed.entry.server_port).toBe(443);
    }

    expect(deriveMasqueNodeNameFromFilename('config.json', 'MyTag')).toBe(
      'MyTag',
    );
    expect(deriveMasqueNodeNameFromFilename('config.json', '')).toBe('config');
  });

  it('supports editing, renaming without collisions, and deleting individual nodes', () => {
    const res = importUsqueFilesBatch({
      currentEntries: [],
      files: [
        {
          fileName: 'node-a.json',
          content: makeSyntheticUsqueJson({
            endpoint_v4: '162.159.198.1:4443',
          }),
        },
        {
          fileName: 'node-b.json',
          content: makeSyntheticUsqueJson({
            endpoint_v4: '162.159.198.2:8443',
          }),
        },
      ],
    });
    const entry1 = parseStoredMasqueEntry(res.nextEntries[1], 1)!;
    const editedRes = updateMasqueEntryAt(res.nextEntries, 1, {
      ...entry1,
      name: 'node-a', // collides with index 0 -> gets unique suffix
      server_port: 2408,
      vhttp: 'h2',
      sni: 'custom.sni.example',
    });
    expect(editedRes.ok).toBe(true);
    if (!editedRes.ok) return;
    // Untouched sibling node #0 remains byte-for-byte identical
    expect(editedRes.nextEntries[0]).toBe(res.nextEntries[0]);
    const parsedEdited = parseStoredMasqueEntry(editedRes.nextEntries[1], 1)!;
    expect(parsedEdited.name).toBe('node-a (2)');
    expect(parsedEdited.server_port).toBe(2408);
    expect(parsedEdited.vhttp).toBe('h2');
    expect(parsedEdited.sni).toBe('custom.sni.example');

    // Editing node #1 into a duplicate of node #0 must be rejected without deleting node #1
    const entry0 = parseStoredMasqueEntry(editedRes.nextEntries[0], 0)!;
    const dupEdit = updateMasqueEntryAt(editedRes.nextEntries, 1, {
      ...entry0,
      name: 'duplicate-attempt',
    });
    expect(dupEdit.ok).toBe(false);
    if (!dupEdit.ok) {
      expect(dupEdit.errorCode).toBe('duplicate_entry');
    }

    const afterDelete = removeMasqueEntryAt(editedRes.nextEntries, 0);
    expect(afterDelete).toHaveLength(1);
    expect(afterDelete[0]).toBe(editedRes.nextEntries[1]);
    expect(parseStoredMasqueEntry(afterDelete[0], 0)?.server).toBe(
      '162.159.198.2',
    );

    expect(dedupeMasqueEntries(afterDelete)).toHaveLength(1);
  });

  it('builds a serialized entry from pre-existing scalar MASQUE form fields', () => {
    const scalar = buildMasqueEntryFromScalarFields({
      name: 'Existing Warp',
      server: '162.159.198.9',
      server_port: '443',
      masque_profile: 'cloudflare',
      masque_private_key: SYNTH_P256_SEC1_PRIV_1,
      masque_public_key: SYNTH_P256_SPKI_PUB_1,
      masque_local_address: '172.16.0.2',
      masque_vhttp_mode: 'auto',
      masque_sni: 'www.apple.com',
    });
    expect(scalar).not.toBeNull();
    expect(scalar?.ip).toBe('172.16.0.2/32');
    expect(scalar?.server_port).toBe(443);
  });

  it('rejects malformed, PKCS#8, missing public_key, and invalid CIDR files without blocking valid nodes or leaking secrets', () => {
    expect(isValidMasquePrivateKeyB64(SYNTH_P256_SEC1_PRIV_1)).toBe(true);
    expect(isValidMasquePrivateKeyB64(SYNTH_P384_SEC1_PRIV)).toBe(true);
    expect(isValidMasquePrivateKeyB64(SYNTH_P256_PKCS8_PRIV_1)).toBe(false);
    expect(isValidMasquePrivateKeyB64('bad-base64!!!')).toBe(false);
    expect(isValidMasquePublicKeyB64(SYNTH_P256_SPKI_PUB_1)).toBe(true);
    expect(isValidMasquePublicKeyB64(SYNTH_P384_SPKI_PUB)).toBe(true);
    expect(isValidMasquePublicKeyB64(SYNTH_P256_RAW_PUB_1)).toBe(false);

    const secretSentinelPriv = 'VVNRVUVfU0VDUkVUX0tFWV8x'; // valid base64 garbage DER
    const secretSentinelPub = 'SYNTH_DO_NOT_LEAK_PUB_KEY!';
    const res = importUsqueFilesBatch({
      currentEntries: [],
      files: [
        {
          fileName: 'valid-cf.json',
          content: makeSyntheticUsqueJson({
            endpoint_v4: '162.159.198.1:4443',
          }),
        },
        {
          fileName: 'pkcs8-priv.json',
          content: makeSyntheticUsqueJson({
            endpoint_v4: '162.159.198.2:443',
            private_key: SYNTH_P256_PKCS8_PRIV_1,
          }),
        },
        {
          fileName: 'garbage-der-priv.json',
          content: makeSyntheticUsqueJson({
            endpoint_v4: '162.159.198.3:443',
            private_key: secretSentinelPriv,
          }),
        },
        {
          fileName: 'raw65-pub.json',
          content: makeSyntheticUsqueJson({
            endpoint_v4: '162.159.198.4:443',
            endpoint_pub_key: SYNTH_P256_RAW_PUB_1,
          }),
        },
        {
          fileName: 'missing-pub-cf.json',
          content: makeSyntheticUsqueJson({
            endpoint_v4: '162.159.198.5:443',
            endpoint_pub_key: '',
          }),
        },
        {
          fileName: 'bad-pub-b64.json',
          content: makeSyntheticUsqueJson({
            endpoint_v4: '162.159.198.6:443',
            endpoint_pub_key: secretSentinelPub,
          }),
        },
        {
          fileName: 'bad-cidr.json',
          content: makeSyntheticUsqueJson({
            endpoint_v4: '162.159.198.7:443',
            ipv4: 'not-an-ip',
            ipv6: '',
          }),
        },
        {
          fileName: 'valid-standard-nokeys.json',
          content: JSON.stringify({
            profile: 'standard',
            endpoint_v4: '162.159.198.8:443',
            ipv4: '172.16.0.8/32',
            uri: 'https://162.159.198.8/.well-known/masque/udp/{target_host}/{target_port}/',
          }),
        },
      ],
    });

    expect(res.addedCount).toBe(2);
    expect(res.nextEntries).toHaveLength(2);
    expect(res.failures.map((f) => [f.fileName, f.errorCode])).toEqual([
      ['pkcs8-priv.json', 'invalid_private_key'],
      ['garbage-der-priv.json', 'invalid_private_key'],
      ['raw65-pub.json', 'invalid_public_key'],
      ['missing-pub-cf.json', 'missing_public_key'],
      ['bad-pub-b64.json', 'invalid_public_key'],
      ['bad-cidr.json', 'invalid_ip'],
    ]);
    const summary = formatMasqueImportSummary(res, tr);
    const dumped = JSON.stringify({ failures: res.failures, summary });
    expect(dumped).not.toContain(secretSentinelPriv);
    expect(dumped).not.toContain(secretSentinelPub);
  });

  it('preserves existing single scalar MASQUE source on failed batch import and re-imports non-destructively', () => {
    const scalar = buildMasqueEntryFromScalarFields({
      name: 'PrimarySingleWarp',
      server: '162.159.198.10',
      server_port: '443',
      masque_profile: 'cloudflare',
      masque_private_key: SYNTH_P256_SEC1_PRIV_1,
      masque_public_key: SYNTH_P256_SPKI_PUB_1,
      masque_local_address: '172.16.0.2/32',
      masque_ipv6: '2606:4700:110::2/128',
      masque_sni: 'www.apple.com',
    })!;

    // Completely failed batch -> must NOT migrate into masque_configs
    const allFailed = applyMasqueBatchImportToSource({
      currentEntries: [],
      scalarExisting: scalar,
      files: [
        { fileName: 'broken.json', content: '{not json' },
        {
          fileName: 'pkcs8.json',
          content: makeSyntheticUsqueJson({
            endpoint_v4: '162.159.198.2:443',
            private_key: SYNTH_P256_PKCS8_PRIV_1,
          }),
        },
      ],
    });
    expect(allFailed.changed).toBe(false);
    expect(allFailed.migratedFromScalar).toBe(false);
    expect(allFailed.nextEntries).toEqual([]);
    expect(allFailed.result.failures).toHaveLength(2);

    // Batch with valid node -> migrates [scalar, valid] cleanly
    const migrated = applyMasqueBatchImportToSource({
      currentEntries: [],
      scalarExisting: scalar,
      files: [
        {
          fileName: 'warp-FRA-162.159.198.2-4443.json',
          content: makeSyntheticUsqueJson({
            endpoint_v4: '162.159.198.2',
            private_key: SYNTH_P256_SEC1_PRIV_2,
            endpoint_pub_key: SYNTH_P256_SPKI_PUB_2,
          }),
        },
        { fileName: 'broken2.json', content: '' },
      ],
    });
    expect(migrated.changed).toBe(true);
    expect(migrated.migratedFromScalar).toBe(true);
    expect(migrated.nextEntries).toHaveLength(2);

    // Rename node #0 and then re-import its original config: duplicate skipped, renamed entry intact
    const parsed0 = parseStoredMasqueEntry(migrated.nextEntries[0], 0)!;
    const renamed = updateMasqueEntryAt(migrated.nextEntries, 0, {
      ...parsed0,
      name: 'RenamedPrimary',
    });
    expect(renamed.ok).toBe(true);
    if (!renamed.ok) return;

    const reimport = importUsqueFilesBatch({
      currentEntries: renamed.nextEntries,
      files: [
        {
          fileName: 'warp-AMS-162.159.198.10-443.json',
          content: makeSyntheticUsqueJson({
            endpoint_v4: '162.159.198.10:443',
            private_key: SYNTH_P256_SEC1_PRIV_1,
            endpoint_pub_key: SYNTH_P256_SPKI_PUB_1,
          }),
        },
        {
          fileName: 'warp-LON-162.159.198.3-8443.json',
          content: makeSyntheticUsqueJson({
            endpoint_v4: '162.159.198.3',
            private_key: SYNTH_P384_SEC1_PRIV,
            endpoint_pub_key: SYNTH_P384_SPKI_PUB,
          }),
        },
      ],
    });
    expect(reimport.duplicateCount).toBe(1);
    expect(reimport.addedCount).toBe(1);
    expect(reimport.nextEntries[0]).toBe(renamed.nextEntries[0]);
    expect(reimport.nextEntries[1]).toBe(renamed.nextEntries[1]);
    expect(extractMasqueNodeNames(reimport.nextEntries)).toEqual([
      'RenamedPrimary',
      'warp-FRA-162.159.198.2-4443',
      'warp-LON-162.159.198.3-8443',
    ]);
  });

  it('computes rename maps and rewrites section, priority balancer, and domain pin references', () => {
    const initial = importUsqueFilesBatch({
      currentEntries: [],
      files: [
        {
          fileName: 'AMS-Edge.json',
          content: makeSyntheticUsqueJson({
            endpoint_v4: '162.159.198.1:4443',
          }),
        },
        {
          fileName: 'FRA-Backup.json',
          content: makeSyntheticUsqueJson({
            endpoint_v4: '162.159.198.2:8443',
          }),
        },
      ],
    }).nextEntries;
    const e0 = parseStoredMasqueEntry(initial[0], 0)!;
    const step1 = updateMasqueEntryAt(initial, 0, {
      ...e0,
      name: 'AMS-Mid',
    });
    expect(step1.ok).toBe(true);
    if (!step1.ok) return;
    const e0Mid = parseStoredMasqueEntry(step1.nextEntries[0], 0)!;
    const step2 = updateMasqueEntryAt(step1.nextEntries, 0, {
      ...e0Mid,
      name: 'AMS-Renamed',
      server_port: 9443,
    });
    expect(step2.ok).toBe(true);
    if (!step2.ok) return;

    const renames = computeMasqueNodeRenames(initial, step2.nextEntries, {
      explicitRenames: [
        ['AMS-Edge', 'AMS-Mid'],
        ['AMS-Mid', 'AMS-Renamed'],
      ],
    });
    expect(renames.get('AMS-Edge')).toBe('AMS-Renamed');
    expect(rewriteMasqueNodeRef('srv:AMS-Edge', renames)).toBe(
      'srv:AMS-Renamed',
    );
    expect(rewriteMasqueNodeRef('AMS-Edge', renames)).toBe('AMS-Renamed');
    expect(rewriteMasqueNodeRef('srv:FRA-Backup', renames)).toBe(
      'srv:FRA-Backup',
    );

    const bsRes = rewriteMasqueBalancerSettingsJson(
      JSON.stringify({
        bal_prio: {
          outbound_group_levels: ['srv:AMS-Edge', 'srv:FRA-Backup', 'direct'],
          include_outbounds: ['AMS-Edge'],
        },
      }),
      renames,
    );
    expect(bsRes.changed).toBe(true);
    expect(JSON.parse(bsRes.value)).toEqual({
      bal_prio: {
        outbound_group_levels: ['srv:AMS-Renamed', 'srv:FRA-Backup', 'direct'],
        include_outbounds: ['AMS-Renamed'],
      },
    });

    const rulesRes = rewriteMasqueDomainRules(
      ['AMS-Edge=chatgpt.com, claude.ai', 'FRA-Backup=2ip.ru'],
      renames,
    );
    expect(rulesRes.changed).toBe(true);
    expect(rulesRes.value).toEqual([
      'AMS-Renamed=chatgpt.com, claude.ai',
      'FRA-Backup=2ip.ru',
    ]);

    expect(extractMasqueEntries(step2.nextEntries)).toHaveLength(2);
    expect(extractMasqueNodeNames(step2.nextEntries, { prefix: 'CF' })).toEqual(
      ['CF AMS-Renamed', 'CF FRA-Backup'],
    );
  });
});
