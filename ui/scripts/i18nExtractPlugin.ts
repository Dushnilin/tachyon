import path from 'node:path';
import ts from 'typescript';
import type { Plugin } from 'vite';

export interface I18nExtractState {
  indexByRu: Map<string, number>;
  ruStrings: string[];
  callCount: number;
}

export interface ExtractResult {
  code: string;
  changed: boolean;
  extracted: number;
}

const I18N_MODULE_RE = /(^|\/)i18n(\/index(\.ts)?)?$/;

export function createI18nExtractState(): I18nExtractState {
  return {
    indexByRu: new Map<string, number>(),
    ruStrings: [],
    callCount: 0,
  };
}

function collectBindingNames(name: ts.BindingName, out: Set<string>): void {
  if (ts.isIdentifier(name)) {
    out.add(name.text);
    return;
  }
  if (ts.isObjectBindingPattern(name) || ts.isArrayBindingPattern(name)) {
    for (const el of name.elements) {
      if (ts.isBindingElement(el)) {
        collectBindingNames(el.name, out);
      }
    }
  }
}

function collectFunctionVarNames(node: ts.Node, out: Set<string>): void {
  if (ts.isVariableStatement(node)) {
    const isBlockScoped = (node.declarationList.flags & ts.NodeFlags.BlockScoped) !== 0;
    if (!isBlockScoped) {
      for (const decl of node.declarationList.declarations) {
        collectBindingNames(decl.name, out);
      }
    }
    return;
  }
  if (
    (ts.isForStatement(node) || ts.isForInStatement(node) || ts.isForOfStatement(node)) &&
    node.initializer &&
    ts.isVariableDeclarationList(node.initializer) &&
    (node.initializer.flags & ts.NodeFlags.BlockScoped) === 0
  ) {
    for (const decl of node.initializer.declarations) {
      collectBindingNames(decl.name, out);
    }
  }
  if (ts.isFunctionLike(node)) {
    return;
  }
  ts.forEachChild(node, (child) => collectFunctionVarNames(child, out));
}

function collectBlockStatementBindings(statements: ts.NodeArray<ts.Statement>, out: Set<string>): void {
  for (const stmt of statements) {
    if (ts.isVariableStatement(stmt)) {
      const isBlockScoped = (stmt.declarationList.flags & ts.NodeFlags.BlockScoped) !== 0;
      if (isBlockScoped) {
        for (const decl of stmt.declarationList.declarations) {
          collectBindingNames(decl.name, out);
        }
      }
    } else if (ts.isFunctionDeclaration(stmt) && stmt.name) {
      out.add(stmt.name.text);
    } else if (ts.isClassDeclaration(stmt) && stmt.name) {
      out.add(stmt.name.text);
    }
  }
}

function collectLocalShadows(node: ts.Node, tracked: Set<string>): string[] {
  const names = new Set<string>();

  if (ts.isBlock(node) || ts.isModuleBlock(node)) {
    collectBlockStatementBindings(node.statements, names);
  } else if (ts.isCaseBlock(node)) {
    for (const clause of node.clauses) {
      collectBlockStatementBindings(clause.statements, names);
    }
  } else if (ts.isCatchClause(node) && node.variableDeclaration) {
    collectBindingNames(node.variableDeclaration.name, names);
  } else if (
    (ts.isForStatement(node) || ts.isForInStatement(node) || ts.isForOfStatement(node)) &&
    node.initializer &&
    ts.isVariableDeclarationList(node.initializer) &&
    (node.initializer.flags & ts.NodeFlags.BlockScoped) !== 0
  ) {
    for (const decl of node.initializer.declarations) {
      collectBindingNames(decl.name, names);
    }
  } else if (ts.isClassExpression(node) && node.name) {
    names.add(node.name.text);
  } else if (ts.isFunctionLike(node)) {
    if (ts.isFunctionExpression(node) && node.name) {
      names.add(node.name.text);
    }
    for (const param of node.parameters) {
      collectBindingNames(param.name, names);
    }
    if (node.body) {
      collectFunctionVarNames(node.body, names);
    }
  }

  const matched: string[] = [];
  for (const name of names) {
    if (tracked.has(name)) {
      matched.push(name);
    }
  }
  return matched;
}

function collectImportedTrNames(sf: ts.SourceFile): Set<string> {
  const localNames = new Set<string>();
  for (const stmt of sf.statements) {
    if (!ts.isImportDeclaration(stmt) || !stmt.importClause || stmt.importClause.isTypeOnly) {
      continue;
    }
    if (!ts.isStringLiteral(stmt.moduleSpecifier)) continue;
    const spec = stmt.moduleSpecifier.text.replace(/\\/g, '/');
    if (!I18N_MODULE_RE.test(spec)) continue;
    const bindings = stmt.importClause.namedBindings;
    if (!bindings || !ts.isNamedImports(bindings)) continue;
    for (const el of bindings.elements) {
      if (el.isTypeOnly) continue;
      const importedName = el.propertyName ? el.propertyName.text : el.name.text;
      if (importedName === 'tr') {
        localNames.add(el.name.text);
      }
    }
  }
  return localNames;
}

const RU_TOKEN_RE = /(['"])__TY_RU_(\d+)__\1/g;

export function extractTrCallsInSource(
  code: string,
  fileName: string,
  state: I18nExtractState,
  usePlaceholder = false,
): ExtractResult {
  const scriptKind = fileName.endsWith('.tsx') ? ts.ScriptKind.TSX : ts.ScriptKind.TS;
  const sf = ts.createSourceFile(fileName, code, ts.ScriptTarget.Latest, false, scriptKind);
  const localTrNames = collectImportedTrNames(sf);
  if (localTrNames.size === 0) {
    return { code, changed: false, extracted: 0 };
  }

  const shadowDepth = new Map<string, number>();
  const replacements: Array<{ start: number; end: number; text: string }> = [];

  const topLevelVars = new Set<string>();
  collectFunctionVarNames(sf, topLevelVars);
  for (const name of topLevelVars) {
    if (localTrNames.has(name)) {
      shadowDepth.set(name, (shadowDepth.get(name) ?? 0) + 1);
    }
  }

  const visit = (node: ts.Node): void => {
    const shadows = collectLocalShadows(node, localTrNames);
    for (const name of shadows) {
      shadowDepth.set(name, (shadowDepth.get(name) ?? 0) + 1);
    }

    if (
      ts.isCallExpression(node) &&
      ts.isIdentifier(node.expression) &&
      localTrNames.has(node.expression.text) &&
      (shadowDepth.get(node.expression.text) ?? 0) === 0 &&
      node.arguments.length === 2
    ) {
      const arg0 = node.arguments[0];
      const arg1 = node.arguments[1];
      if (ts.isStringLiteral(arg0) || ts.isNoSubstitutionTemplateLiteral(arg0)) {
        const ruText = arg0.text;
        if (
          usePlaceholder &&
          (ts.isStringLiteral(arg1) || ts.isNoSubstitutionTemplateLiteral(arg1)) &&
          arg1.text === ruText
        ) {
          replacements.push({
            start: node.getStart(sf),
            end: node.getEnd(),
            text: JSON.stringify(ruText),
          });
        } else {
          let idx = state.indexByRu.get(ruText);
          if (idx === undefined) {
            idx = state.ruStrings.length;
            state.indexByRu.set(ruText, idx);
            state.ruStrings.push(ruText);
          }
          state.callCount += 1;
          replacements.push({
            start: arg0.getStart(sf),
            end: arg0.getEnd(),
            text: usePlaceholder ? `"__TY_RU_${idx}__"` : String(idx),
          });
        }
      }
    }

    ts.forEachChild(node, visit);

    for (const name of shadows) {
      shadowDepth.set(name, (shadowDepth.get(name) ?? 1) - 1);
    }
  };

  visit(sf);

  if (replacements.length === 0) {
    return { code, changed: false, extracted: 0 };
  }

  replacements.sort((a, b) => b.start - a.start);
  let out = code;
  for (const r of replacements) {
    out = out.slice(0, r.start) + r.text + out.slice(r.end);
  }
  return { code: out, changed: true, extracted: replacements.length };
}

export function tachyonI18nExtractPlugin(): Plugin {
  const state = createI18nExtractState();
  let srcPrefix = '';

  return {
    name: 'tachyon-i18n-extract',
    apply: 'build',
    // Runs right after tachyonEditionStripPlugin (registered first) and before esbuild TS->JS transpilation.
    enforce: 'pre',
    configResolved(config) {
      const resolved = path.resolve(config.root, 'src').replace(/\\/g, '/');
      srcPrefix = resolved.endsWith('/') ? resolved : `${resolved}/`;
    },
    buildStart() {
      state.indexByRu.clear();
      state.ruStrings = [];
      state.callCount = 0;
    },
    transform(code, id) {
      if (process.env.VITEST) return null;
      if (/[?&](raw|url)\b/.test(id)) return null;
      const cleanId = id.split('?')[0].replace(/\\/g, '/');
      if (!srcPrefix || !cleanId.startsWith(srcPrefix)) return null;
      if (!cleanId.endsWith('.ts') && !cleanId.endsWith('.tsx')) return null;
      if (cleanId.endsWith('.test.ts') || cleanId.endsWith('.test.tsx') || cleanId.endsWith('.d.ts')) {
        return null;
      }
      if (cleanId === `${srcPrefix}i18n/index.ts`) return null;
      if (!code.includes('tr')) return null;

      const result = extractTrCallsInSource(code, cleanId, state, true);
      if (!result.changed) return null;
      return { code: result.code, map: null };
    },
    generateBundle(_options, bundle) {
      if (process.env.VITEST) return;
      const chunks = Object.values(bundle)
        .filter((item): item is Extract<typeof item, { type: 'chunk' }> => item.type === 'chunk')
        .sort((a, b) => (a.fileName < b.fileName ? -1 : a.fileName > b.fileName ? 1 : 0));
      const oldToNew = new Map<number, number>();
      const compactStrings: string[] = [];
      for (const item of chunks) {
        item.code = item.code.replace(RU_TOKEN_RE, (full, _q, rawId) => {
          const oldId = Number(rawId);
          if (!(oldId >= 0 && oldId < state.ruStrings.length)) return full;
          let next = oldToNew.get(oldId);
          if (next === undefined) {
            next = compactStrings.length;
            oldToNew.set(oldId, next);
            compactStrings.push(state.ruStrings[oldId]);
          }
          return String(next);
        });
        if (item.code.includes('__TY_RU_')) {
          throw new Error(`Unresolved i18n placeholder left in ${item.fileName}`);
        }
      }
      const json = JSON.stringify(compactStrings);
      this.emitFile({
        type: 'asset',
        fileName: 'i18n/ru.json',
        source: json,
      });
      const rawKb = (Buffer.byteLength(json, 'utf8') / 1024).toFixed(2);
      console.log(
        `Extracted ${compactStrings.length} unique RU strings (${state.callCount} calls, tree-shaken from ${state.ruStrings.length}) -> i18n/ru.json (${rawKb} KB raw)`,
      );
    },
  };
}
