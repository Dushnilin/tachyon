import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { parse } from '@babel/parser';
import traverseModule from '@babel/traverse';
import ts from 'typescript';
import { describe, expect, it, vi } from 'vitest';

const traverse =
  typeof traverseModule?.default === 'function'
    ? traverseModule.default
    : traverseModule;

const testsDir = path.dirname(fileURLToPath(import.meta.url));
const viewsDir = path.resolve(testsDir, '../../views');

function readViewSource(name) {
  return fs.readFileSync(path.join(viewsDir, name), 'utf8');
}

function parseTsAst(source) {
  return parse(source, {
    sourceType: 'module',
    plugins: ['typescript'],
    allowReturnOutsideFunction: true,
  });
}

function transpileSnippet(code) {
  return ts.transpileModule(code, {
    compilerOptions: {
      target: ts.ScriptTarget.ES2022,
      module: ts.ModuleKind.None,
    },
  }).outputText;
}

function extractFunctionDecl(ast, source, name) {
  let slice = '';
  traverse(ast, {
    FunctionDeclaration(p) {
      if (
        p.node.id?.name === name &&
        p.node.start != null &&
        p.node.end != null
      ) {
        slice = source.slice(p.node.start, p.node.end);
        p.stop();
      }
    },
  });
  if (!slice) {
    throw new Error(`FunctionDeclaration ${name} not found`);
  }
  return slice;
}

function extractVarInit(ast, source, name) {
  let slice = '';
  traverse(ast, {
    VariableDeclarator(p) {
      if (
        p.node.id?.type === 'Identifier' &&
        p.node.id.name === name &&
        p.node.init &&
        p.node.init.start != null &&
        p.node.init.end != null
      ) {
        slice = source.slice(p.node.init.start, p.node.init.end);
        p.stop();
      }
    },
  });
  if (!slice) {
    throw new Error(`VariableDeclarator ${name} not found`);
  }
  return slice;
}

function extractAssignedPropRhs(ast, source, objName, propName, predicate) {
  let slice = '';
  traverse(ast, {
    AssignmentExpression(p) {
      const left = p.node.left;
      if (
        left?.type === 'MemberExpression' &&
        left.object?.type === 'Identifier' &&
        left.object.name === objName &&
        left.property?.type === 'Identifier' &&
        left.property.name === propName &&
        p.node.right.start != null &&
        p.node.right.end != null
      ) {
        const candidate = source.slice(p.node.right.start, p.node.right.end);
        if (!predicate || predicate(candidate)) {
          slice = candidate;
          p.stop();
        }
      }
    },
  });
  if (!slice) {
    throw new Error(`Assignment ${objName}.${propName} not found`);
  }
  return slice;
}

const sectionSource = readViewSource('section.ts');
const sectionAst = parseTsAst(sectionSource);
const tachyonSource = readViewSource('tachyon.ts');
const tachyonAst = parseTsAst(tachyonSource);
const outboundsSource = readViewSource('outbounds.ts');
const outboundsAst = parseTsAst(outboundsSource);
const conditionsSource = readViewSource('conditions.ts');
const conditionsAst = parseTsAst(conditionsSource);

describe('Tachyon 2.0 beta.16 section & modal regressions', () => {
  it('getLinkedSectionConditionIds returns [] for composite condition types, children, members, and expressions', () => {
    const normalizeFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'normalizeOptionValues',
    );
    const parseRefsFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'parseConditionRefs',
    );
    const isCompositeFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'isCompositeConditionRecord',
    );
    const getLinkedFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'getLinkedSectionConditionIds',
    );

    const store = {
      sec_all: { '.type': 'section', condition_refs: ['cond_all'] },
      cond_all: { '.type': 'condition', condition_type: 'all' },
      sec_any: { '.type': 'section', condition_refs: ['cond_any'] },
      cond_any: { '.type': 'condition', condition_type: 'any' },
      sec_not: { '.type': 'section', condition_refs: ['cond_not'] },
      cond_not: { '.type': 'condition', condition_type: 'not' },
      sec_comp: { '.type': 'section', condition_refs: ['cond_comp'] },
      cond_comp: { '.type': 'condition', condition_type: 'composite' },
      sec_and: { '.type': 'section', condition_refs: ['cond_and'] },
      cond_and: { '.type': 'condition', condition_type: 'and' },
      sec_or: { '.type': 'section', condition_refs: ['cond_or'] },
      cond_or: { '.type': 'condition', condition_type: 'or' },
      sec_children: { '.type': 'section', condition_refs: ['cond_children'] },
      cond_children: {
        '.type': 'condition',
        condition_type: 'atomic',
        children: ['c1', 'c2'],
      },
      sec_members: { '.type': 'section', condition_refs: ['cond_members'] },
      cond_members: {
        '.type': 'condition',
        condition_type: 'atomic',
        members: ['c1'],
      },
      sec_expr: { '.type': 'section', condition_refs: ['cond_expr'] },
      cond_expr: {
        '.type': 'condition',
        condition_type: 'atomic',
        expression: 'c1 AND c2',
      },
      sec_implicit: { '.type': 'section' },
      cond_sec_implicit: { '.type': 'condition', condition_type: 'all' },
      sec_atomic: { '.type': 'section', condition_refs: ['cond_atomic'] },
      cond_atomic: { '.type': 'condition', condition_type: 'atomic' },
    };

    const uciMock = {
      get: (_pkg, sid, opt) => {
        const rec = store[sid];
        if (!rec) return null;
        return opt ? (rec[opt] ?? null) : rec;
      },
    };

    const factory = new Function(
      'uci',
      'UCI_PACKAGE',
      transpileSnippet(`
        ${normalizeFn}
        ${parseRefsFn}
        ${isCompositeFn}
        ${getLinkedFn}
        return getLinkedSectionConditionIds;
      `),
    );
    const getLinked = factory(uciMock, 'tachyon');

    for (const sid of [
      'sec_all',
      'sec_any',
      'sec_not',
      'sec_comp',
      'sec_and',
      'sec_or',
      'sec_children',
      'sec_members',
      'sec_expr',
      'sec_implicit',
    ]) {
      expect(getLinked(sid), `${sid} must not link as editable`).toEqual([]);
    }

    expect(getLinked('sec_atomic')).toEqual(['cond_atomic']);
  });

  it('outbound_source_refs.write handles subscription_urls arrays without ReferenceError: asArray', () => {
    let writeSnippet = '';
    traverse(sectionAst, {
      CallExpression(p) {
        const callee = p.node.callee;
        const args = p.node.arguments || [];
        if (
          callee?.type === 'MemberExpression' &&
          callee.property?.type === 'Identifier' &&
          callee.property.name === 'taboption' &&
          args[2]?.type === 'StringLiteral' &&
          args[2].value === 'outbound_source_refs'
        ) {
          const stmtParent = p.findParent((par) => par.isBlockStatement?.());
          if (
            stmtParent?.node?.start != null &&
            stmtParent?.node?.end != null
          ) {
            const blockCode = sectionSource.slice(
              stmtParent.node.start,
              stmtParent.node.end,
            );
            const blockAst = parseTsAst(blockCode);
            writeSnippet = extractAssignedPropRhs(
              blockAst,
              blockCode,
              'o',
              'write',
              (code) =>
                code.includes('outbound_source_refs') &&
                code.includes('subscription_urls'),
            );
            p.stop();
          }
        }
      },
    });
    expect(writeSnippet).toBeTruthy();

    const checkNoUndefinedAsArray = (ast, fileLabel) => {
      const hits = [];
      traverse(ast, {
        CallExpression(p) {
          if (
            p.node.callee?.type === 'Identifier' &&
            p.node.callee.name === 'asArray'
          ) {
            hits.push(p.node.loc?.start?.line ?? 0);
          }
        },
      });
      expect(hits, `undefined asArray() calls in ${fileLabel}`).toEqual([]);
    };
    checkNoUndefinedAsArray(sectionAst, 'section.ts');
    checkNoUndefinedAsArray(tachyonAst, 'tachyon.ts');

    const normalizeFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'normalizeOptionValues',
    );
    const records = {
      Main: { '.type': 'section', outbound_source_refs: ['src_sub_1'] },
      src_sub_1: {
        '.type': 'outbound_source',
        url: 'https://keep-single.example/sub',
        source_type: 'subscription',
      },
      qwe: {
        '.type': 'outbound_source',
        subscription_urls: ['https://futurefast.ru/api/sub/-Vv7GccuQjydvZDz'],
        source_type: 'subscription',
      },
      old_unused: {
        '.type': 'outbound_source',
        subscription_urls: ['https://removed.example/sub'],
        source_type: 'subscription',
      },
      sub_keep_qwe: {
        '.type': 'subscription_url',
        section: 'Main',
        url: 'https://futurefast.ru/api/sub/-Vv7GccuQjydvZDz',
      },
      sub_orphan: {
        '.type': 'subscription_url',
        section: 'Main',
        url: 'https://removed.example/sub',
      },
    };
    const removed = [];
    const uciMock = {
      get: (_pkg, sid, opt) =>
        opt ? (records[sid]?.[opt] ?? null) : (records[sid] ?? null),
      set: (_pkg, sid, opt, val) => {
        records[sid] = records[sid] || {};
        records[sid][opt] = val;
      },
      unset: (_pkg, sid, opt) => {
        if (records[sid]) delete records[sid][opt];
      },
      remove: (_pkg, sid) => {
        removed.push(sid);
        delete records[sid];
      },
      sections: (_pkg, type) =>
        Object.entries(records)
          .filter(([, v]) => v['.type'] === type)
          .map(([k, v]) => ({ '.name': k, ...v })),
    };

    const writeFn = new Function(
      'uci',
      'UCI_PACKAGE',
      'unsetIfPresent',
      transpileSnippet(`
        ${normalizeFn}
        return (${writeSnippet});
      `),
    )(uciMock, 'tachyon', (sid, opt) => uciMock.unset('tachyon', sid, opt));

    expect(() => writeFn('Main', ['src_sub_1', 'qwe'])).not.toThrow();
    expect(records.Main.outbound_source_refs).toEqual(['src_sub_1', 'qwe']);
    expect(removed).toEqual(['sub_orphan']);
    expect(records.sub_keep_qwe).toBeTruthy();
  });

  it('registers hidden and match_all options only once via section.taboption', () => {
    const counts = { hidden: 0, match_all: 0 };
    traverse(sectionAst, {
      CallExpression(p) {
        const callee = p.node.callee;
        if (
          callee?.type === 'MemberExpression' &&
          callee.object?.type === 'Identifier' &&
          callee.object.name === 'section' &&
          callee.property?.type === 'Identifier' &&
          callee.property.name === 'taboption'
        ) {
          const optName = p.node.arguments?.[2];
          if (
            optName?.type === 'StringLiteral' &&
            Object.prototype.hasOwnProperty.call(counts, optName.value)
          ) {
            counts[optName.value] += 1;
          }
        }
      },
    });
    expect(counts.hidden).toBe(1);
    expect(counts.match_all).toBe(1);
  });

  it('handleModalSave catches synchronous errors and inserts error banner before .button-row', async () => {
    const modalSaveSnippet = extractAssignedPropRhs(
      tachyonAst,
      tachyonSource,
      'sectionRef',
      'handleModalSave',
      (code) => code.includes('showModalSaveError'),
    );

    const makeMockNode = (cls = '') => {
      const children = [];
      const listeners = {};
      const node = {
        className: cls,
        parentNode: null,
        children,
        isConnected: true,
        scrollIntoView: vi.fn(),
        remove: vi.fn(() => {
          if (node.parentNode) {
            const idx = node.parentNode.children.indexOf(node);
            if (idx >= 0) node.parentNode.children.splice(idx, 1);
            node.parentNode = null;
          }
          node.isConnected = false;
        }),
        appendChild(ch) {
          if (ch && typeof ch === 'object') ch.parentNode = node;
          children.push(ch);
          return ch;
        },
        insertBefore(newNode, refNode) {
          if (newNode && typeof newNode === 'object') newNode.parentNode = node;
          const idx = children.indexOf(refNode);
          if (idx >= 0) children.splice(idx, 0, newNode);
          else children.push(newNode);
          return newNode;
        },
        addEventListener(t, cb) {
          (listeners[t] ||= []).push(cb);
        },
        removeEventListener(t, cb) {
          listeners[t] = (listeners[t] || []).filter((f) => f !== cb);
        },
        querySelector(sel) {
          if (sel.includes(':scope >')) {
            throw new SyntaxError('mock DOM does not parse :scope');
          }
          const tokens = sel.split(',').map((s) => s.trim());
          const match = (n) =>
            tokens.some((tok) => {
              if (tok.startsWith('.')) {
                return (n.className || '').split(/\s+/).includes(tok.slice(1));
              }
              return false;
            });
          const walk = (root) => {
            for (const c of root.children || []) {
              if (c && typeof c === 'object') {
                if (match(c)) return c;
                const deep = walk(c);
                if (deep) return deep;
              }
            }
            return null;
          };
          return walk(node);
        },
        querySelectorAll: () => [],
      };
      return node;
    };

    const modalEl = makeMockNode('cbi-modal');
    const bodyEl = makeMockNode('cbi-section');
    const buttonRow = makeMockNode('button-row');
    modalEl.appendChild(bodyEl);
    modalEl.appendChild(buttonRow);

    const EMock = (tag, attrs, children) => {
      const n = makeMockNode(attrs?.class || tag);
      n.children = Array.isArray(children) ? children : [children];
      return n;
    };

    const prevDoc = globalThis.document;
    const prevE = globalThis.E;
    const prevConsoleError = globalThis.console.error;
    globalThis.console.error = vi.fn();
    globalThis.document = {
      querySelector: (sel) => (sel.includes('.cbi-modal') ? modalEl : null),
    };
    globalThis.E = EMock;

    try {
      const sectionRef = {
        handleModalCancel: vi.fn(),
        _refreshStudioDeck: vi.fn(),
      };
      const fn = new Function(
        'sectionRef',
        'origModalSave',
        'UCI_PACKAGE',
        'sanitizeUciDeletes',
        'persistSavedGridChanges',
        'uci',
        'ui',
        'dom',
        '_',
        'E',
        transpileSnippet(`
          return (${modalSaveSnippet});
        `),
      );
      const handleModalSave = fn(
        sectionRef,
        null,
        'tachyon',
        () => {},
        () => {},
        {},
        { addNotification: vi.fn() },
        {},
        (s) => s,
        EMock,
      );

      const failingMap = {
        section: 'Main',
        save: () => {
          throw new ReferenceError('boom');
        },
      };

      await expect(
        handleModalSave.call(sectionRef, failingMap, {}),
      ).resolves.toBeUndefined();
      const idxBanner = modalEl.children.findIndex((c) =>
        (c.className || '').includes('tachyon-modal-save-error'),
      );
      const idxBtnRow = modalEl.children.indexOf(buttonRow);
      expect(idxBanner).toBeGreaterThanOrEqual(0);
      expect(idxBanner).toBeLessThan(idxBtnRow);
      expect(sectionRef.handleModalCancel).not.toHaveBeenCalled();
    } finally {
      globalThis.console.error = prevConsoleError;
      globalThis.document = prevDoc;
      globalThis.E = prevE;
    }
  });

  it('openEntityModalDirect with targetSid opens modal directly without leaving Dashboard tab', () => {
    const openFnSnippet = extractVarInit(
      tachyonAst,
      tachyonSource,
      'openEntityModalDirect',
    );
    const subTabMap = extractVarInit(
      tachyonAst,
      tachyonSource,
      'subTabToEntityType',
    );
    const entityMap = extractVarInit(
      tachyonAst,
      tachyonSource,
      'entityTypeToSubTab',
    );

    const topTabClick = vi.fn();
    const sidebarSubClick = vi.fn();
    const renderMoreOptionsModal = vi.fn();
    const activateAppShellNavKey = vi.fn(() => true);

    const prevDoc = globalThis.document;
    const prevWin = globalThis.window;
    globalThis.document = {
      querySelector: (sel) => {
        if (sel.includes('.tachyon-sidebar__subitem')) {
          return { click: sidebarSubClick };
        }
        if (sel.includes('.cbi-tabmenu')) {
          return { click: topTabClick };
        }
        if (sel.includes('.tachyon-studio-card')) {
          return { offsetParent: null, scrollIntoView: vi.fn() };
        }
        return null;
      },
    };
    globalThis.window = {};

    try {
      const openEntityModalDirect = new Function(
        'gridSectionRegistry',
        'main',
        'ui',
        'selectSectionSubTabFn',
        'activeSectionSubTab',
        transpileSnippet(`
          const subTabToEntityType = ${subTabMap};
          const entityTypeToSubTab = ${entityMap};
          return (${openFnSnippet});
        `),
      )(
        { section: { renderMoreOptionsModal } },
        { activateAppShellNavKey },
        { hideModal: vi.fn() },
        vi.fn(),
        'sections',
      );

      openEntityModalDirect('section', 'Main', 'sections');

      expect(renderMoreOptionsModal).toHaveBeenCalledWith('Main');
      expect(topTabClick).not.toHaveBeenCalled();
      expect(sidebarSubClick).not.toHaveBeenCalled();
      expect(activateAppShellNavKey).not.toHaveBeenCalled();
    } finally {
      globalThis.document = prevDoc;
      globalThis.window = prevWin;
    }
  });

  it('outbounds.ts removes unbound grp typo in Clone handler and cleans subscription_urls in _target_sections.write', () => {
    const grpHits = [];
    traverse(outboundsAst, {
      Identifier(p) {
        if (
          p.node.name === 'grp' &&
          p.isReferencedIdentifier?.() &&
          !p.scope.hasBinding('grp')
        ) {
          grpHits.push(p.node.loc?.start?.line ?? 0);
        }
      },
    });
    expect(grpHits).toEqual([]);

    let writeSnippet = '';
    traverse(outboundsAst, {
      CallExpression(p) {
        const args = p.node.arguments || [];
        if (
          args[2]?.type === 'StringLiteral' &&
          args[2].value === '_target_sections'
        ) {
          const stmtParent = p.findParent((par) => par.isBlockStatement?.());
          if (
            stmtParent?.node?.start != null &&
            stmtParent?.node?.end != null
          ) {
            const blockCode = outboundsSource.slice(
              stmtParent.node.start,
              stmtParent.node.end,
            );
            const blockAst = parseTsAst(blockCode);
            writeSnippet = extractAssignedPropRhs(
              blockAst,
              blockCode,
              'o',
              'write',
            );
            p.stop();
          }
        }
      },
    });
    expect(writeSnippet).toContain('subscription_urls');
  });

  it('persistSavedGridChanges surfaces apply_unchecked HTTP/JSON errors instead of swallowing them', async () => {
    const extractErrFn = extractFunctionDecl(
      tachyonAst,
      tachyonSource,
      'extractApplyErrorText',
    );
    const persistFn = extractFunctionDecl(
      tachyonAst,
      tachyonSource,
      'persistSavedGridChanges',
    );

    const addNotification = vi.fn();
    const setIndicator = vi.fn();
    const refreshStudioDeck = vi.fn();
    const uiMock = {
      addNotification,
      changes: {
        changes: { tachyon: [['set', 'Main', 'enabled', '1']] },
        setIndicator,
      },
    };
    const uciMock = {
      save: vi.fn().mockResolvedValue(undefined),
    };
    const fetchMock = vi.fn().mockResolvedValue({
      ok: false,
      status: 400,
      text: () =>
        Promise.resolve(
          JSON.stringify({
            success: false,
            error: 'tachyon-core check failed: unknown field',
          }),
        ),
    });

    const compiled = transpileSnippet(`
      ${extractErrFn}
      ${persistFn}
      return persistSavedGridChanges;
    `);
    const runPersist = new Function(
      'sanitizeUciDeletes',
      'hasPendingUciStateChanges',
      'uci',
      'fetch',
      'ui',
      'E',
      '_',
      compiled,
    )(
      () => {},
      () => true,
      uciMock,
      fetchMock,
      uiMock,
      (_tag, _attrs, text) => ({ text }),
      (s) => s,
    );

    await expect(
      runPersist({ _refreshStudioDeck: refreshStudioDeck }, 'Main'),
    ).rejects.toThrow('tachyon-core check failed: unknown field');

    expect(addNotification).toHaveBeenCalledTimes(1);
    expect(addNotification.mock.calls[0][1]).toEqual({
      text: 'tachyon-core check failed: unknown field',
    });
    expect(addNotification.mock.calls[0][2]).toBe('danger');
    expect(setIndicator).not.toHaveBeenCalled();
    expect(Object.keys(uiMock.changes.changes)).toHaveLength(1);
    expect(refreshStudioDeck).toHaveBeenCalledTimes(1);
  });

  it('conditions.ts setArrayIfChanged unsets user_domains when cleared even if raw value was empty array or string', () => {
    const asArrayFn = extractFunctionDecl(
      conditionsAst,
      conditionsSource,
      'asArray',
    );
    const asRefFn = extractFunctionDecl(
      conditionsAst,
      conditionsSource,
      'asReferenceArray',
    );
    const unsetFn = extractFunctionDecl(
      conditionsAst,
      conditionsSource,
      'unsetIfPresent',
    );
    const setArrFn = extractFunctionDecl(
      conditionsAst,
      conditionsSource,
      'setArrayIfChanged',
    );

    const compiled = transpileSnippet(`
      ${asArrayFn}
      ${asRefFn}
      ${unsetFn}
      ${setArrFn}
      return setArrayIfChanged;
    `);

    for (const initial of [['example.com'], [], '']) {
      const store = {
        values: {
          tachyon: {
            cond_1: {
              user_domains: initial,
            },
          },
        },
        deletes: {},
      };
      const unsetMock = vi.fn((_pkg, sid, key) => {
        delete store.values.tachyon[sid][key];
      });
      const setMock = vi.fn((_pkg, sid, key, val) => {
        store.values.tachyon[sid][key] = val;
      });
      const uciMock = {
        state: store,
        get: (_pkg, sid, key) => store.values.tachyon[sid]?.[key],
        unset: unsetMock,
        set: setMock,
      };
      const setArrayIfChanged = new Function('UCI_PACKAGE', 'uci', compiled)(
        'tachyon',
        uciMock,
      );

      setArrayIfChanged('cond_1', 'user_domains', []);
      expect(unsetMock).toHaveBeenCalledWith(
        'tachyon',
        'cond_1',
        'user_domains',
      );
      expect(
        Object.prototype.hasOwnProperty.call(
          store.values.tachyon.cond_1,
          'user_domains',
        ),
      ).toBe(false);
    }
  });

  it('#764: section handleModalSave persists balancer_settings before parentMap.load/reset and detects balancer_settings-only changes', async () => {
    const getUciFingerprintFn = extractFunctionDecl(
      tachyonAst,
      tachyonSource,
      'getUciStateFingerprint',
    );
    const isEmptyObjFn = extractFunctionDecl(
      tachyonAst,
      tachyonSource,
      'isEmptyObject',
    );
    const cloneModalValFn = extractFunctionDecl(
      tachyonAst,
      tachyonSource,
      'cloneModalFormValue',
    );
    const areModalEqFn = extractFunctionDecl(
      tachyonAst,
      tachyonSource,
      'areModalFormValuesEqual',
    );
    const attachGuardFn = extractFunctionDecl(
      tachyonAst,
      tachyonSource,
      'attachModalNoOpParseGuard',
    );
    const sanitizeDeletesFn = extractFunctionDecl(
      tachyonAst,
      tachyonSource,
      'sanitizeUciDeletes',
    );
    const areUciEqFn = extractFunctionDecl(
      tachyonAst,
      tachyonSource,
      'areUciValuesEqual',
    );
    const modalSaveSnippet = extractAssignedPropRhs(
      tachyonAst,
      tachyonSource,
      'sectionRef',
      'handleModalSave',
      (code) =>
        code.includes('__hasAnyModalChanges') &&
        code.includes('persistSavedGridChanges'),
    );

    const events = [];
    const uciState = {
      creates: { tachyon: {} },
      changes: { tachyon: {} },
      deletes: { tachyon: {} },
      values: {
        tachyon: {
          warp_test: {
            '.type': 'section',
            balancer_refs: ['bal_wa_src_VoryNet_WARP'],
          },
        },
      },
    };
    const uciMock = {
      state: uciState,
      get(_pkg, sid, opt) {
        const ch = uciState.changes.tachyon?.[sid]?.[opt];
        if (ch !== undefined) return ch;
        return uciState.values.tachyon?.[sid]?.[opt] ?? null;
      },
      set(_pkg, sid, opt, val) {
        const pkgChanges = (uciState.changes.tachyon ||= {});
        (pkgChanges[sid] ||= {})[opt] = val;
      },
      unset(_pkg, sid, opt) {
        if (uciState.changes.tachyon?.[sid]) {
          delete uciState.changes.tachyon[sid][opt];
        }
      },
    };

    const persistMock = vi.fn(async () => {
      events.push(
        `persist:${uciMock.get('tachyon', 'warp_test', 'balancer_settings')}`,
      );
    });
    const parentMap = {
      load: vi.fn(async () => {
        events.push('parentLoad');
      }),
      reset: vi.fn(async () => {
        events.push('parentReset');
      }),
    };
    const targetMap = {
      section: 'warp_test',
      parent: parentMap,
      children: [],
      checkDepends: () => {},
      save: vi.fn(async (beforeCb) => {
        events.push('targetSave');
        if (typeof beforeCb === 'function') beforeCb();
      }),
    };
    const sectionRef = {
      handleModalCancel: vi.fn(() => {
        events.push('handleModalCancel');
      }),
      _refreshStudioDeck: vi.fn(),
    };

    const compileFactory = new Function(
      'UCI_PACKAGE',
      'uci',
      'sectionRef',
      'origModalSave',
      'persistSavedGridChanges',
      'ui',
      'dom',
      '_',
      'E',
      transpileSnippet(`
        ${isEmptyObjFn}
        ${areUciEqFn}
        ${cloneModalValFn}
        ${areModalEqFn}
        ${getUciFingerprintFn}
        ${sanitizeDeletesFn}
        ${attachGuardFn}
        const handleModalSave = (${modalSaveSnippet});
        return { attachModalNoOpParseGuard, handleModalSave };
      `),
    );

    const { attachModalNoOpParseGuard, handleModalSave } = compileFactory(
      'tachyon',
      uciMock,
      sectionRef,
      null,
      persistMock,
      { addNotification: vi.fn() },
      { findClassInstance: () => targetMap },
      (s) => s,
      (t, _a, c) => ({ tag: t, children: c }),
    );

    // 1. Open section modal, then change balancer_settings inside nested gear modal.
    attachModalNoOpParseGuard(targetMap, 'warp_test');
    const expectedBs = JSON.stringify({
      bal_wa_src_VoryNet_WARP: {
        filter_mode: 'include',
        include_outbounds: [
          'warp-auto-src_VoryNet_WARP-2',
          'warp-auto-src_VoryNet_WARP-3',
        ],
      },
    });
    uciMock.set('tachyon', 'warp_test', 'balancer_settings', expectedBs);
    expect(targetMap.__hasAnyModalChanges()).toBe(true);

    // 2. Click main Save on section modal -> persistSavedGridChanges must run BEFORE parentMap.load/reset!
    await handleModalSave.call(sectionRef, targetMap, {});
    expect(persistMock).toHaveBeenCalledTimes(1);
    expect(parentMap.load).toHaveBeenCalledTimes(1);
    expect(parentMap.reset).toHaveBeenCalledTimes(1);
    expect(sectionRef.handleModalCancel).toHaveBeenCalledTimes(1);
    expect(events).toEqual([
      'targetSave',
      `persist:${expectedBs}`,
      'parentLoad',
      'parentReset',
      'handleModalCancel',
    ]);
  });

  it('#764: safe export modal includes execCommand clipboard fallback and Download JSON button', () => {
    expect(outboundsSource).toContain("document.execCommand?.('copy')");
    expect(outboundsSource).toContain(
      'warp-auto-${sectionId}-safe-export.json',
    );
    expect(sectionSource).toContain('__tachyonLiveDynlistFormvalueWrapped');
  });

  it('#796: Device filter (source_ip_cidr) preserves MAC selections across write, linked condition sync, and load', () => {
    const normalizeOptsFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'normalizeOptionValues',
    );
    const normalizeDynFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'normalizeDynamicListItems',
    );
    const parseCondRefsFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'parseConditionRefs',
    );
    const linkedExistsFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'linkedSectionExists',
    );
    const makeUniqueCondFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'makeUniqueLinkedConditionId',
    );
    const isCompCondFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'isCompositeConditionRecord',
    );
    const getLinkedIdsFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'getLinkedSectionConditionIds',
    );
    const getLinkedIdFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'getLinkedSectionConditionId',
    );
    const getSecOrCondFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'getSectionOrLinkedConditionOption',
    );
    const detachFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'detachSharedLinkedConditionIds',
    );
    const captureInitFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'captureInitialConditionRefs',
    );
    const syncLinkedFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'syncLinkedConditionOption',
    );
    const getConfigListFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'getConfigListValues',
    );
    const strArrEqFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'stringArraysEqual',
    );
    const writeListFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'writeListOption',
    );
    const unsetIfPresentFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'unsetIfPresent',
    );
    const normMacFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'normalizeLocalMacToken',
    );
    const normDevTokFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'normalizeDeviceMatchToken',
    );
    const addDeviceFieldFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'addLocalDeviceSubnetDynamicField',
    );
    const makeExclusiveFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'makeDeviceOptionsExclusive',
    );
    const linkedKeysInit = extractVarInit(
      sectionAst,
      sectionSource,
      'LINKED_CONDITION_OPTION_KEYS',
    );

    const store = {
      values: {
        tachyon: {
          sec_mac: {
            '.type': 'section',
            '.name': 'sec_mac',
            condition_refs: ['cond_sec_mac'],
          },
          cond_sec_mac: {
            '.type': 'condition',
            '.name': 'cond_sec_mac',
          },
        },
      },
      deletes: {},
    };
    const uciMock = {
      state: store,
      get(_pkg, sid, opt) {
        const rec = store.values.tachyon[sid];
        if (!rec) return undefined;
        return opt ? rec[opt] : rec;
      },
      set(_pkg, sid, opt, val) {
        store.values.tachyon[sid] ||= { '.type': 'section', '.name': sid };
        store.values.tachyon[sid][opt] = Array.isArray(val) ? val.slice() : val;
      },
      unset(_pkg, sid, opt) {
        if (store.values.tachyon[sid]) {
          delete store.values.tachyon[sid][opt];
        }
      },
      add(_pkg, type, name) {
        store.values.tachyon[name] = { '.type': type, '.name': name };
        return name;
      },
      sections(_pkg, type) {
        return Object.values(store.values.tachyon).filter(
          (item) => !type || item['.type'] === type,
        );
      },
    };

    const formMock = {
      DynamicList: function DynamicList() {},
    };
    formMock.DynamicList.prototype.formvalue = () => [];

    const compileFactory = new Function(
      'UCI_PACKAGE',
      'uci',
      'form',
      'main',
      'localDevices',
      '_',
      transpileSnippet(`
        const LINKED_CONDITION_OPTION_KEYS = ${linkedKeysInit};
        const initialConditionRefsBySection = new Map();
        const initialLinkedConditionIdsBySection = new Map();
        const initialPoolConditionSnapshotBySection = new Map();
        ${normalizeOptsFn}
        ${normalizeDynFn}
        ${parseCondRefsFn}
        ${linkedExistsFn}
        ${makeUniqueCondFn}
        ${isCompCondFn}
        ${getLinkedIdsFn}
        ${getLinkedIdFn}
        ${getSecOrCondFn}
        ${detachFn}
        ${captureInitFn}
        ${syncLinkedFn}
        ${getConfigListFn}
        ${strArrEqFn}
        ${writeListFn}
        ${unsetIfPresentFn}
        ${normMacFn}
        ${normDevTokFn}
        ${addDeviceFieldFn}
        ${makeExclusiveFn}
        return { addLocalDeviceSubnetDynamicField, captureInitialConditionRefs, makeDeviceOptionsExclusive };
      `),
    );

    const {
      addLocalDeviceSubnetDynamicField,
      captureInitialConditionRefs,
      makeDeviceOptionsExclusive,
    } = compileFactory(
      'tachyon',
      uciMock,
      formMock,
      {
        validateSubnet: () => ({ valid: true }),
        parseValueList: (v) =>
          Array.isArray(v)
            ? v
            : String(v || '')
                .split(/[\s,]+/)
                .filter(Boolean),
      },
      {},
      (s) => s,
    );

    const optionsByKey = {};
    const sectionStub = {
      taboption(_tab, _ctor, key, label, description) {
        const opt = {
          key,
          label,
          description,
          depends: () => {},
        };
        optionsByKey[key] = opt;
        return opt;
      },
    };

    const sourceIpOption = addLocalDeviceSubnetDynamicField(sectionStub, {
      key: 'source_ip_cidr',
      label: 'Device filter',
      description: 'Device filter desc',
    });
    const fullyRoutedOption = addLocalDeviceSubnetDynamicField(sectionStub, {
      key: 'fully_routed_ips',
      label: 'Forced device routing',
      description: 'Forced desc',
    });
    makeDeviceOptionsExclusive(sourceIpOption, fullyRoutedOption);
    captureInitialConditionRefs('sec_mac');

    // User selects a MAC (hyphen-separated input) and an IP in Device filter.
    sourceIpOption.write('sec_mac', ['AA-BB-CC-DD-EE-01', '192.168.1.50']);

    expect(uciMock.get('tachyon', 'sec_mac', 'source_ip_cidr')).toEqual([
      '192.168.1.50',
    ]);
    expect(uciMock.get('tachyon', 'sec_mac', 'source_macs')).toEqual([
      'aa:bb:cc:dd:ee:01',
    ]);
    expect(uciMock.get('tachyon', 'cond_sec_mac', 'source_ip_cidr')).toEqual([
      '192.168.1.50',
    ]);
    expect(uciMock.get('tachyon', 'cond_sec_mac', 'source_macs')).toEqual([
      'aa:bb:cc:dd:ee:01',
    ]);

    // After backend apply/export (where MAC lives in source_macs), reopening the modal must reload both.
    expect(sourceIpOption.load('sec_mac')).toEqual([
      '192.168.1.50',
      'aa:bb:cc:dd:ee:01',
    ]);

    // Clearing Device filter must remove both source_ip_cidr and source_macs cleanly.
    sourceIpOption.write('sec_mac', []);
    expect(uciMock.get('tachyon', 'sec_mac', 'source_ip_cidr')).toBeUndefined();
    expect(uciMock.get('tachyon', 'sec_mac', 'source_macs')).toBeUndefined();
    expect(
      uciMock.get('tachyon', 'cond_sec_mac', 'source_macs'),
    ).toBeUndefined();
    expect(sourceIpOption.load('sec_mac')).toEqual([]);

    // Non-split device fields (e.g. fully_routed_ips) must also normalize hyphenated MACs to colons.
    fullyRoutedOption.write('sec_mac', ['AA-BB-CC-DD-EE-02', '192.168.1.60']);
    expect(uciMock.get('tachyon', 'sec_mac', 'fully_routed_ips')).toEqual([
      'aa:bb:cc:dd:ee:02',
      '192.168.1.60',
    ]);
  });

  it('#804: pool condition transitions (1->2, 2->1, 0->2, 1->other), OR default, attachModalNoOpParseGuard cfgVal snapshot, and live preview', async () => {
    const isEmptyObjFn = extractFunctionDecl(
      tachyonAst,
      tachyonSource,
      'isEmptyObject',
    );
    const areUciEqFn = extractFunctionDecl(
      tachyonAst,
      tachyonSource,
      'areUciValuesEqual',
    );
    const cloneModalValFn = extractFunctionDecl(
      tachyonAst,
      tachyonSource,
      'cloneModalFormValue',
    );
    const areModalEqFn = extractFunctionDecl(
      tachyonAst,
      tachyonSource,
      'areModalFormValuesEqual',
    );
    const getUciFingerprintFn = extractFunctionDecl(
      tachyonAst,
      tachyonSource,
      'getUciStateFingerprint',
    );
    const sanitizeDeletesFn = extractFunctionDecl(
      tachyonAst,
      tachyonSource,
      'sanitizeUciDeletes',
    );
    const attachGuardFn = extractFunctionDecl(
      tachyonAst,
      tachyonSource,
      'attachModalNoOpParseGuard',
    );

    const normalizeOptsFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'normalizeOptionValues',
    );
    const normalizeDynFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'normalizeDynamicListItems',
    );
    const parseCondRefsFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'parseConditionRefs',
    );
    const linkedExistsFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'linkedSectionExists',
    );
    const makeUniqueCondFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'makeUniqueLinkedConditionId',
    );
    const isCompCondFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'isCompositeConditionRecord',
    );
    const getLinkedIdsFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'getLinkedSectionConditionIds',
    );
    const getLinkedIdFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'getLinkedSectionConditionId',
    );
    const getSecOrCondFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'getSectionOrLinkedConditionOption',
    );
    const detachFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'detachSharedLinkedConditionIds',
    );
    const areNormLinkedEqFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'areNormalizedLinkedConditionValuesEqual',
    );
    const captureInitFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'captureInitialConditionRefs',
    );
    const pruneStaleFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'pruneStaleMirroredPoolConditionOptions',
    );
    const skipMirrorFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'shouldSkipUneditedPoolConditionMirrorWrite',
    );
    const syncLinkedFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'syncLinkedConditionOption',
    );
    const getConfigListFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'getConfigListValues',
    );
    const strArrEqFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'stringArraysEqual',
    );
    const writeListFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'writeListOption',
    );
    const unsetIfPresentFn = extractFunctionDecl(
      sectionAst,
      sectionSource,
      'unsetIfPresent',
    );
    const linkedKeysInit = extractVarInit(
      sectionAst,
      sectionSource,
      'LINKED_CONDITION_OPTION_KEYS',
    );
    const scalarKeysInit = extractVarInit(
      sectionAst,
      sectionSource,
      'SCALAR_LINKED_CONDITION_KEYS',
    );

    // Verify condition_operator option defaults to 'or' first with rmempty = false
    expect(sectionSource).toMatch(
      /'condition_operator'[\s\S]{0,400}o\.default\s*=\s*'or'[\s\S]{0,80}o\.rmempty\s*=\s*false[\s\S]{0,120}o\.value\('or'/,
    );

    const makeStoreEnv = (initialRecords) => {
      const state = {
        creates: { tachyon: {} },
        changes: { tachyon: {} },
        deletes: { tachyon: {} },
        values: {
          tachyon: JSON.parse(JSON.stringify(initialRecords)),
        },
      };
      const uciMock = {
        state,
        get(_pkg, sid, opt) {
          const rec = state.values.tachyon[sid];
          if (!rec) return null;
          if (!opt) return rec;
          return rec[opt] !== undefined ? rec[opt] : null;
        },
        set(_pkg, sid, opt, val) {
          state.values.tachyon[sid] ||= { '.type': 'section', '.name': sid };
          state.values.tachyon[sid][opt] = Array.isArray(val)
            ? val.slice()
            : val;
        },
        unset(_pkg, sid, opt) {
          if (state.values.tachyon[sid]) {
            delete state.values.tachyon[sid][opt];
          }
        },
        add(_pkg, type, name) {
          state.values.tachyon[name] = { '.type': type, '.name': name };
          return name;
        },
        sections(_pkg, type) {
          return Object.entries(state.values.tachyon)
            .filter(([, v]) => !type || v['.type'] === type)
            .map(([k, v]) => ({ '.name': k, ...v }));
        },
      };

      const helpers = new Function(
        'UCI_PACKAGE',
        'uci',
        transpileSnippet(`
          const LINKED_CONDITION_OPTION_KEYS = ${linkedKeysInit};
          const SCALAR_LINKED_CONDITION_KEYS = ${scalarKeysInit};
          const initialConditionRefsBySection = new Map();
          const initialLinkedConditionIdsBySection = new Map();
          const initialPoolConditionSnapshotBySection = new Map();
          ${isEmptyObjFn}
          ${areUciEqFn}
          ${cloneModalValFn}
          ${areModalEqFn}
          ${getUciFingerprintFn}
          ${sanitizeDeletesFn}
          ${attachGuardFn}
          ${normalizeOptsFn}
          ${normalizeDynFn}
          ${parseCondRefsFn}
          ${linkedExistsFn}
          ${makeUniqueCondFn}
          ${isCompCondFn}
          ${getLinkedIdsFn}
          ${getLinkedIdFn}
          ${getSecOrCondFn}
          ${detachFn}
          ${areNormLinkedEqFn}
          ${captureInitFn}
          ${pruneStaleFn}
          ${skipMirrorFn}
          ${syncLinkedFn}
          ${getConfigListFn}
          ${strArrEqFn}
          ${writeListFn}
          ${unsetIfPresentFn}
          return {
            attachModalNoOpParseGuard,
            captureInitialConditionRefs,
            pruneStaleMirroredPoolConditionOptions,
            syncLinkedConditionOption,
            getConfigListValues,
            writeListOption,
            parseConditionRefs,
            unsetIfPresent,
          };
        `),
      )('tachyon', uciMock);

      const buildModal = (sid) => {
        helpers.captureInitialConditionRefs(sid);
        const formValues = {
          condition_refs: helpers.parseConditionRefs(
            uciMock.get('tachyon', sid, 'condition_refs'),
          ),
          condition_operator:
            uciMock.get('tachyon', sid, 'condition_operator') || 'or',
          community_lists: helpers.getConfigListValues(sid, 'community_lists'),
        };
        const makeOpt = (option, cfgFn, writeFn, removeFn) => ({
          option,
          isActive: () => true,
          isValid: () => true,
          formvalue: () => formValues[option],
          cfgvalue: () => cfgFn(sid),
          parse(targetSid) {
            const val = this.formvalue(targetSid);
            if (val == null || (Array.isArray(val) && val.length === 0)) {
              removeFn(targetSid);
            } else {
              writeFn(targetSid, val);
            }
            return Promise.resolve();
          },
        });

        const condRefsOpt = makeOpt(
          'condition_refs',
          (s) =>
            helpers.parseConditionRefs(
              uciMock.get('tachyon', s, 'condition_refs'),
            ),
          (s, val) => {
            const refs = Array.from(new Set(helpers.parseConditionRefs(val)));
            if (refs.length) uciMock.set('tachyon', s, 'condition_refs', refs);
            else helpers.unsetIfPresent(s, 'condition_refs');
            helpers.pruneStaleMirroredPoolConditionOptions(s);
          },
          (s) => {
            helpers.unsetIfPresent(s, 'condition_refs');
            helpers.pruneStaleMirroredPoolConditionOptions(s);
          },
        );
        const condOpOpt = makeOpt(
          'condition_operator',
          (s) => uciMock.get('tachyon', s, 'condition_operator'),
          (s, val) => uciMock.set('tachyon', s, 'condition_operator', val),
          () => {},
        );
        const commListsOpt = makeOpt(
          'community_lists',
          (s) => helpers.getConfigListValues(s, 'community_lists'),
          (s, val) => helpers.writeListOption(s, 'community_lists', val),
          (s) => {
            helpers.unsetIfPresent(s, 'community_lists');
            helpers.syncLinkedConditionOption(s, 'community_lists', null);
          },
        );

        const children = [condRefsOpt, condOpOpt, commListsOpt];
        const modalMap = {
          section: sid,
          children: [{ section: sid, cfgsections: () => [sid], children }],
          async save() {
            for (const opt of children) {
              await opt.parse(sid);
            }
          },
        };
        helpers.attachModalNoOpParseGuard(modalMap, sid);
        return { formValues, modalMap, commListsOpt };
      };

      return { uciMock, helpers, buildModal };
    };

    // 1. 1 -> 2 transition (['cond_ai'] -> ['cond_ai', 'cond_custom'])
    //    Must NOT copy cond_ai.community_lists onto sec, must prune stale mirror on sec, and default operator to 'or'.
    {
      const { uciMock, buildModal } = makeStoreEnv({
        sec_pool: {
          '.type': 'section',
          '.name': 'sec_pool',
          condition_refs: ['cond_ai'],
          // Even if an older version mirrored cond_ai onto sec_pool, 1 -> 2 must clean it up!
          community_lists: ['openai', 'anthropic', 'google_ai'],
        },
        cond_ai: {
          '.type': 'condition',
          '.name': 'cond_ai',
          name: 'AI & Cloud Services',
          condition_type: 'atomic',
          community_lists: ['openai', 'anthropic', 'google_ai'],
        },
        cond_custom: {
          '.type': 'condition',
          '.name': 'cond_custom',
          name: 'Custom Domains',
          condition_type: 'atomic',
          user_domains: ['custom.example'],
        },
      });

      const { formValues, modalMap, commListsOpt } = buildModal('sec_pool');
      expect(formValues.community_lists).toEqual([
        'openai',
        'anthropic',
        'google_ai',
      ]);
      formValues.condition_refs = ['cond_ai', 'cond_custom'];
      await modalMap.save();

      expect(uciMock.get('tachyon', 'sec_pool', 'condition_refs')).toEqual([
        'cond_ai',
        'cond_custom',
      ]);
      expect(uciMock.get('tachyon', 'sec_pool', 'condition_operator')).toBe(
        'or',
      );
      expect(uciMock.get('tachyon', 'sec_pool', 'community_lists')).toBeNull();
      // Even if writeListOption is called directly without NoOp guard, unedited pool lists must not copy onto sec_pool
      commListsOpt.parse('sec_pool');
      expect(uciMock.get('tachyon', 'sec_pool', 'community_lists')).toBeNull();
      expect(uciMock.get('tachyon', 'cond_ai', 'community_lists')).toEqual([
        'openai',
        'anthropic',
        'google_ai',
      ]);
      expect(
        uciMock.get('tachyon', 'cond_custom', 'community_lists'),
      ).toBeNull();
    }

    // 2. 2 -> 1 transition (['cond_ai', 'cond_custom'] -> ['cond_ai'])
    //    Must NEVER wipe cond_ai.community_lists!
    {
      const { uciMock, helpers, buildModal } = makeStoreEnv({
        sec_two: {
          '.type': 'section',
          '.name': 'sec_two',
          condition_refs: ['cond_ai', 'cond_custom'],
          condition_operator: 'or',
        },
        cond_ai: {
          '.type': 'condition',
          '.name': 'cond_ai',
          name: 'AI & Cloud Services',
          condition_type: 'atomic',
          community_lists: ['openai', 'anthropic', 'google_ai'],
        },
        cond_custom: {
          '.type': 'condition',
          '.name': 'cond_custom',
          name: 'Custom Domains',
          condition_type: 'atomic',
          user_domains: ['custom.example'],
        },
      });

      const { formValues, modalMap } = buildModal('sec_two');
      expect(formValues.community_lists).toEqual([]);
      formValues.condition_refs = ['cond_ai'];
      await modalMap.save();

      expect(uciMock.get('tachyon', 'sec_two', 'condition_refs')).toEqual([
        'cond_ai',
      ]);
      expect(uciMock.get('tachyon', 'cond_ai', 'community_lists')).toEqual([
        'openai',
        'anthropic',
        'google_ai',
      ]);
      // Direct syncLinkedConditionOption(..., null) after 2 -> 1 must also be a strict no-op
      helpers.syncLinkedConditionOption('sec_two', 'community_lists', null);
      expect(uciMock.get('tachyon', 'cond_ai', 'community_lists')).toEqual([
        'openai',
        'anthropic',
        'google_ai',
      ]);
    }

    // 3. 0 -> 2 transition ([] -> ['cond_ai', 'cond_custom'])
    {
      const { uciMock, buildModal } = makeStoreEnv({
        sec_zero: {
          '.type': 'section',
          '.name': 'sec_zero',
        },
        cond_ai: {
          '.type': 'condition',
          '.name': 'cond_ai',
          name: 'AI & Cloud Services',
          condition_type: 'atomic',
          community_lists: ['openai', 'anthropic', 'google_ai'],
        },
        cond_custom: {
          '.type': 'condition',
          '.name': 'cond_custom',
          name: 'Custom Domains',
          condition_type: 'atomic',
          user_domains: ['custom.example'],
        },
      });

      const { formValues, modalMap } = buildModal('sec_zero');
      expect(formValues.condition_refs).toEqual([]);
      formValues.condition_refs = ['cond_ai', 'cond_custom'];
      await modalMap.save();

      expect(uciMock.get('tachyon', 'sec_zero', 'condition_refs')).toEqual([
        'cond_ai',
        'cond_custom',
      ]);
      expect(uciMock.get('tachyon', 'sec_zero', 'condition_operator')).toBe(
        'or',
      );
      expect(uciMock.get('tachyon', 'sec_zero', 'community_lists')).toBeNull();
      expect(uciMock.get('tachyon', 'cond_ai', 'community_lists')).toEqual([
        'openai',
        'anthropic',
        'google_ai',
      ]);
    }
  });

  it('reads live form values in optionListValues for dns_server validation (#884)', () => {
    const sectionSrc = readViewSource('section.ts');
    const ast = parseTsAst(sectionSrc);
    const fnSnippets = {};
    traverse(ast, {
      FunctionDeclaration(p) {
        const name = p.node.id?.name;
        if (
          name === 'optionListValues' ||
          name === 'currentLiveDynamicListValues'
        ) {
          fnSnippets[name] = sectionSrc.slice(p.node.start, p.node.end);
        }
      },
    });
    expect(fnSnippets.optionListValues).toBeTruthy();
    expect(fnSnippets.currentLiveDynamicListValues).toBeTruthy();

    const makeEvaluator = (doc, uciGet) => {
      const code = transpileSnippet(
        `${fnSnippets.currentLiveDynamicListValues}\n${fnSnippets.optionListValues}\nreturn optionListValues;`,
      );
      const L = {
        toArray: (v) =>
          Array.isArray(v) ? v : v == null || v === '' ? [] : [v],
      };
      return new Function('UCI_PACKAGE', 'document', 'uci', 'L', code)(
        'tachyon',
        doc,
        { get: uciGet },
        L,
      );
    };

    // 1. Live multiselect handle with empty UCI -> returns live server
    const liveEval = makeEvaluator(undefined, () => []);
    const msHandle = {
      element: { isConnected: true },
      getValues: () => ['https://dns.magicdns.ru/dns-query'],
    };
    const optMs = {
      option: 'dns_server',
      cfgvalue: () => [],
      __tachyonMultiSelectBySection: new Map([['sec_new', msHandle]]),
    };
    expect(liveEval(optMs, 'sec_new')).toEqual([
      'https://dns.magicdns.ru/dns-query',
    ]);

    // 2. Live DOM DynamicList with empty UCI -> returns hidden items
    const fakeDoc = {
      getElementById: (id) =>
        id === 'cbid.tachyon.sec_new.dns_server'
          ? {
              tagName: 'DIV',
              querySelectorAll: () => [
                { value: 'https://dns.magicdns.ru/dns-query' },
              ],
              querySelector: () => null,
            }
          : null,
    };
    const domEval = makeEvaluator(fakeDoc, () => []);
    expect(
      domEval({ option: 'dns_server', cfgvalue: () => [] }, 'sec_new'),
    ).toEqual(['https://dns.magicdns.ru/dns-query']);

    // 3. Removed last item in live widget while UCI still has old value -> returns []
    const clearedOpt = {
      option: 'dns_server',
      cfgvalue: () => ['1.1.1.1'],
      __tachyonMultiSelectBySection: new Map([
        ['sec_edit', { element: { isConnected: true }, getValues: () => [] }],
      ]),
    };
    expect(liveEval(clearedOpt, 'sec_edit')).toEqual([]);

    // 4. Unmounted widget -> falls back to cfgvalue / uci.get
    expect(
      liveEval(
        { option: 'dns_server', cfgvalue: () => ['8.8.8.8'] },
        'sec_off',
      ),
    ).toEqual(['8.8.8.8']);
    expect(
      makeEvaluator(undefined, () => ['9.9.9.9'])(
        { option: 'dns_server' },
        'sec_off',
      ),
    ).toEqual(['9.9.9.9']);
  });
});
