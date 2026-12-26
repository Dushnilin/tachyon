// @ts-nocheck
/* eslint-disable */
import { view, form, baseclass, dom, fs, network, rpc, uci, ui, widgets } from '../../runtime';
import * as main from '../main';
import localDevices from './local_devices';
import dnsSpeedTest from './dns_speed_test';
import settings from './settings';
import section from './section';
import conditions from './conditions';
import outbounds from './outbounds';
import balancers from './balancers';
/* @tachyon-full-only:start */
import _fullServer from './server';
import _fullParental from './parental';
/* @tachyon-full-only:end */
const server = typeof _fullServer !== 'undefined' ? _fullServer : null;
const parental = typeof _fullParental !== 'undefined' ? _fullParental : null;
import dashboard from './dashboard';
import monitoring from './monitoring';
import diagnostic from './diagnostic';
import updates from './updates';
/* eslint-disable */
// @ts-nocheck

// Global settings

// Sections

// Modular Conditions, Outbounds, Balancers (#242)



// Server

// Parental Control

// Dashboard

// Monitoring

// Diagnostic

// Updates

const UCI_PACKAGE = main.TACHYON_UCI_PACKAGE;
const CBI_PREFIX = UCI_PACKAGE;

function extractApplyErrorText(res, rawBody) {
  let payload = null;
  if (rawBody && String(rawBody).trim()) {
    try {
      payload = JSON.parse(rawBody);
    } catch (_parseErr) {
      payload = null;
    }
  }
  if (!res || !res.ok || (payload && payload.success === false)) {
    const detail =
      payload?.error ||
      payload?.message ||
      (rawBody ? String(rawBody).trim() : '') ||
      `HTTP ${res?.status ?? 'error'}`;
    return String(detail);
  }
  return '';
}

function persistSavedGridChanges(sectionRef, targetSectionId) {
  try {
    sanitizeUciDeletes(targetSectionId);
    const saveDone =
      hasPendingUciStateChanges() &&
      typeof uci !== 'undefined' &&
      typeof uci.save === 'function'
        ? Promise.resolve(uci.save())
        : Promise.resolve();
    return saveDone
      .then(() =>
        fetch('/api/ui/sections/apply', {
          method: 'POST',
        }),
      )
      .then((res) => {
        if (!res) {
          throw new Error(
            typeof _ === 'function'
              ? _('Failed to apply configuration')
              : 'Failed to apply configuration',
          );
        }
        return Promise.resolve(typeof res.text === 'function' ? res.text() : '')
          .catch(() => '')
          .then((rawBody) => {
            const errText = extractApplyErrorText(res, rawBody);
            if (errText) {
              throw new Error(errText);
            }
            return null;
          });
      })
      .then(() => {
        if (typeof ui !== 'undefined' && ui.changes) {
          ui.changes.changes = {};
          if (typeof ui.changes.setIndicator === 'function') {
            ui.changes.setIndicator(0);
          }
        }
        return null;
      })
      .catch((err) => {
        const errText =
          err?.message ||
          String(err || '') ||
          (typeof _ === 'function'
            ? _('Failed to apply configuration')
            : 'Failed to apply configuration');
        if (
          typeof ui !== 'undefined' &&
          typeof ui.addNotification === 'function' &&
          typeof E === 'function'
        ) {
          ui.addNotification(null, E('p', {}, errText), 'danger');
        }
        throw err instanceof Error ? err : new Error(errText);
      })
      .finally(() => {
        if (typeof sectionRef?._refreshStudioDeck === 'function') {
          sectionRef._refreshStudioDeck();
        }
      });
  } catch (err) {
    if (typeof sectionRef?._refreshStudioDeck === 'function') {
      sectionRef._refreshStudioDeck();
    }
    return Promise.reject(err);
  }
}

function bindServerModalLifecycle(sectionRef) {
  const serverSave = sectionRef.handleModalSave;
  const serverCancel = sectionRef.handleModalCancel;

  sectionRef.handleModalSave = function (modalMap, ev) {
    const targetMap =
      modalMap ||
      (typeof this.getActiveModalMap === 'function'
        ? dom.findClassInstance(this.getActiveModalMap())
        : null);
    const targetSectionId =
      targetMap?.section ||
      targetMap?.children?.[0]?.section ||
      sectionRef.addedSection ||
      '';
    let saveSucceeded = false;
    let res;
    try {
      res = serverSave
        ? serverSave.apply(this, arguments)
        : form.GridSection.prototype.handleModalSave.apply(this, arguments);
    } catch (err) {
      return Promise.reject(err);
    }
    return Promise.resolve(res)
      .then((val) => {
        if (val !== false) {
          saveSucceeded = true;
        }
        return val;
      })
      .finally(() => {
        if (saveSucceeded) {
          persistSavedGridChanges(sectionRef, targetSectionId).catch(
            () => null,
          );
        }
      });
  };

  sectionRef.handleModalCancel = function (modalMap, ev, isSaving) {
    let res;
    try {
      res = serverCancel
        ? serverCancel.apply(this, arguments)
        : form.GridSection.prototype.handleModalCancel.apply(this, arguments);
    } catch (err) {
      return Promise.reject(err);
    }
    return Promise.resolve(res).finally(() => {
      if (!isSaving && typeof sectionRef._refreshStudioDeck === 'function') {
        window.setTimeout(() => sectionRef._refreshStudioDeck(), 80);
      }
    });
  };
}

function renderSectionAdd(sectionRef, extra_class) {
  const el = form.GridSection.prototype.renderSectionAdd.apply(sectionRef, [
    extra_class,
  ]);
  const nameEl = el.querySelector('.cbi-section-create-name');

  ui.addValidator(
    nameEl,
    'uciname',
    true,
    (value) => {
      const button = el.querySelector('.cbi-section-create > .cbi-button-add');
      const uciconfig = sectionRef.uciconfig || sectionRef.map.config;

      if (!value) {
        button.disabled = true;
        return true;
      }

      if (uci.get(uciconfig, value)) {
        button.disabled = true;
        return _('Expecting: %s').format(_('unique UCI identifier'));
      }

      button.disabled = null;
      return true;
    },
    'blur',
    'keyup',
  );

  return el;
}

function getRuleEditButtonText() {
  return _('Edit');
}

function createSvgIcon(children, attrs = {}) {
  const baseAttrs = {
    viewBox: '0 0 24 24',
    width: '16',
    height: '16',
    fill: 'none',
    stroke: 'currentColor',
    'stroke-width': '2',
    'stroke-linecap': 'round',
    'stroke-linejoin': 'round',
    'aria-hidden': 'true',
    focusable: 'false',
    ...attrs,
  };
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  Object.entries(baseAttrs).forEach(([key, value]) =>
    svg.setAttribute(key, `${value}`),
  );
  children.forEach(({ tag, attrs: childAttrs }) => {
    const node = document.createElementNS('http://www.w3.org/2000/svg', tag);
    Object.entries(childAttrs).forEach(([key, value]) =>
      node.setAttribute(key, `${value}`),
    );
    svg.appendChild(node);
  });
  return svg;
}

function createCloneIcon() {
  return createSvgIcon([
    {
      tag: 'rect',
      attrs: { x: '9', y: '9', width: '12', height: '12', rx: '2.5' },
    },
    {
      tag: 'path',
      attrs: {
        d: 'M6 15H5.5A2.5 2.5 0 0 1 3 12.5v-7A2.5 2.5 0 0 1 5.5 3h7A2.5 2.5 0 0 1 15 5.5V6',
      },
    },
  ]);
}

function isEmptyObject(obj) {
  if (!obj || typeof obj !== 'object') return true;
  for (const key in obj) {
    if (Object.prototype.hasOwnProperty.call(obj, key)) return false;
  }
  return true;
}

function areUciValuesEqual(a, b) {
  if (Array.isArray(a) && Array.isArray(b)) {
    return (
      a.length === b.length &&
      a.every((v, i) => String(v ?? '') === String(b[i] ?? ''))
    );
  }
  if (Array.isArray(a) || Array.isArray(b)) {
    return false;
  }
  return String(a ?? '') === String(b ?? '');
}

function cloneModalFormValue(val) {
  if (Array.isArray(val)) {
    return val.map((v) => String(v ?? ''));
  }
  if (val === null || val === undefined) {
    return '';
  }
  return String(val);
}

function areModalFormValuesEqual(a, b) {
  const normA = cloneModalFormValue(a);
  const normB = cloneModalFormValue(b);
  if (Array.isArray(normA) && Array.isArray(normB)) {
    return (
      normA.length === normB.length && normA.every((v, i) => v === normB[i])
    );
  }
  if (Array.isArray(normA)) {
    return normA.length === 0 && normB === '';
  }
  if (Array.isArray(normB)) {
    return normB.length === 0 && normA === '';
  }
  return normA === normB;
}

function getUciStateFingerprint() {
  const state = typeof uci !== 'undefined' ? uci.state : null;
  if (!state) return '';
  try {
    return JSON.stringify({
      creates: state.creates?.[UCI_PACKAGE] || {},
      changes: state.changes?.[UCI_PACKAGE] || {},
      deletes: state.deletes?.[UCI_PACKAGE] || {},
      reorder: Boolean(state.reorder?.[UCI_PACKAGE]),
    });
  } catch (_e) {
    return '';
  }
}

function hasPendingUciStateChanges() {
  const state = typeof uci !== 'undefined' ? uci.state : null;
  if (!state) return false;
  return (
    !isEmptyObject(state.creates?.[UCI_PACKAGE]) ||
    !isEmptyObject(state.changes?.[UCI_PACKAGE]) ||
    !isEmptyObject(state.deletes?.[UCI_PACKAGE]) ||
    Boolean(state.reorder?.[UCI_PACKAGE])
  );
}

function sanitizeUciDeletes(targetSectionId) {
  const state = typeof uci !== 'undefined' ? uci.state : null;
  if (!state) {
    return;
  }

  const creates = state.creates?.[UCI_PACKAGE] || {};
  const values = state.values?.[UCI_PACKAGE] || {};
  const deletes = state.deletes?.[UCI_PACKAGE];

  if (deletes) {
    for (const sid in deletes) {
      if (creates[sid] || !values[sid]) {
        delete deletes[sid];
        continue;
      }

      if (deletes[sid] !== true && typeof deletes[sid] === 'object') {
        for (const opt in deletes[sid]) {
          if (!Object.prototype.hasOwnProperty.call(values[sid], opt)) {
            delete deletes[sid][opt];
          }
        }
        if (isEmptyObject(deletes[sid])) {
          delete deletes[sid];
        }
      }
    }

    if (
      targetSectionId &&
      (creates[targetSectionId] || !values[targetSectionId])
    ) {
      delete deletes[targetSectionId];
    }

    if (isEmptyObject(state.deletes[UCI_PACKAGE])) {
      delete state.deletes[UCI_PACKAGE];
    }
  }

  const changes = state.changes?.[UCI_PACKAGE];
  if (changes) {
    for (const sid in changes) {
      if (
        creates[sid] ||
        !values[sid] ||
        state.deletes?.[UCI_PACKAGE]?.[sid] === true
      ) {
        if (creates[sid] && changes[sid] && typeof changes[sid] === 'object') {
          Object.assign(creates[sid], changes[sid]);
        }
        delete changes[sid];
        continue;
      }

      if (changes[sid] && typeof changes[sid] === 'object') {
        for (const opt in changes[sid]) {
          if (
            Object.prototype.hasOwnProperty.call(values[sid], opt) &&
            !state.deletes?.[UCI_PACKAGE]?.[sid]?.[opt] &&
            areUciValuesEqual(values[sid][opt], changes[sid][opt])
          ) {
            delete changes[sid][opt];
          }
        }
        if (isEmptyObject(changes[sid])) {
          delete changes[sid];
        }
      }
    }

    if (isEmptyObject(state.changes[UCI_PACKAGE])) {
      delete state.changes[UCI_PACKAGE];
    }
  }
}

function attachModalNoOpParseGuard(modalMap, defaultSid) {
  if (!modalMap || !defaultSid) return;
  sanitizeUciDeletes(defaultSid);
  if (typeof modalMap.checkDepends === 'function') {
    modalMap.checkDepends();
  }
  const initialUciFingerprint = getUciStateFingerprint();
  const initialBalancerSettings =
    typeof uci !== 'undefined' && typeof uci.get === 'function'
      ? (uci.get(UCI_PACKAGE, defaultSid, 'balancer_settings') ?? null)
      : null;
  const trackedPairs = [];

  const guardSectionOptions = (secObj) => {
    if (!secObj || !Array.isArray(secObj.children)) return;
    const sectionIds =
      typeof secObj.cfgsections === 'function'
        ? secObj.cfgsections()
        : [secObj.section || defaultSid].filter(Boolean);

    secObj.children.forEach((opt) => {
      if (!opt || opt.disable) return;
      if (opt.subsection) {
        guardSectionOptions(opt.subsection);
        return;
      }

      const initialStateBySid = new Map();
      sectionIds.forEach((sid) => {
        if (
          !sid ||
          uci.state?.creates?.[UCI_PACKAGE]?.[sid] ||
          !uci.state?.values?.[UCI_PACKAGE]?.[sid]
        ) {
          return;
        }
        initialStateBySid.set(sid, {
          active: Boolean(opt.isActive(sid)),
          formVal: cloneModalFormValue(opt.formvalue(sid)),
          cfgVal:
            typeof opt.cfgvalue === 'function'
              ? cloneModalFormValue(opt.cfgvalue(sid))
              : undefined,
        });
        trackedPairs.push({ opt, sid });
      });

      const isOptChangedForSid = (targetOpt, sid) => {
        const snap = initialStateBySid.get(sid);
        if (!snap) return true;
        if (
          uci.state?.creates?.[UCI_PACKAGE]?.[sid] ||
          !uci.state?.values?.[UCI_PACKAGE]?.[sid]
        ) {
          return true;
        }
        const currentActive = Boolean(targetOpt.isActive(sid));
        if (currentActive !== snap.active) {
          return true;
        }
        if (!currentActive) {
          return false;
        }
        const ownerId =
          typeof targetOpt.childOwner === 'function'
            ? targetOpt.childOwner(sid)
            : sid;
        if (
          targetOpt.pendingChildSettings &&
          !isEmptyObject(targetOpt.pendingChildSettings[ownerId])
        ) {
          return true;
        }
        const curVal = targetOpt.formvalue(sid);
        if (!areModalFormValuesEqual(curVal, snap.formVal)) {
          return true;
        }
        if (areModalFormValuesEqual(snap.formVal, snap.cfgVal)) {
          return false;
        }
        return !areModalFormValuesEqual(curVal, targetOpt.cfgvalue(sid));
      };

      opt.__isModalOptChangedForSid = isOptChangedForSid;
      opt.__modalDefaultSid = defaultSid;

      if (!opt.__tachyonNoOpGuardAttached) {
        opt.__tachyonNoOpGuardAttached = true;
        const origParse = opt.parse;
        opt.parse = function (sid) {
          const guardFn = this.__isModalOptChangedForSid;
          if (typeof guardFn !== 'function') {
            return origParse.apply(this, arguments);
          }
          const targetSid = sid ?? this.__modalDefaultSid;
          if (!guardFn(this, targetSid)) {
            if (
              Boolean(this.isActive(targetSid)) &&
              typeof this.isValid === 'function' &&
              !this.isValid(targetSid)
            ) {
              return origParse.apply(this, arguments);
            }
            return Promise.resolve();
          }
          return origParse.apply(this, arguments);
        };
      }
    });
  };

  if (Array.isArray(modalMap.children)) {
    modalMap.children.forEach((secObj) => guardSectionOptions(secObj));
  }

  modalMap.__clearModalNoOpGuards = function () {
    trackedPairs.forEach(({ opt }) => {
      if (opt) {
        opt.__isModalOptChangedForSid = null;
        opt.__modalDefaultSid = null;
      }
    });
  };

  modalMap.__hasAnyModalChanges = function () {
    if (getUciStateFingerprint() !== initialUciFingerprint) {
      return true;
    }
    const currentBalancerSettings =
      typeof uci !== 'undefined' && typeof uci.get === 'function'
        ? (uci.get(UCI_PACKAGE, defaultSid, 'balancer_settings') ?? null)
        : null;
    if (currentBalancerSettings !== initialBalancerSettings) {
      return true;
    }
    return trackedPairs.some(({ opt, sid }) =>
      typeof opt.__isModalOptChangedForSid === 'function'
        ? opt.__isModalOptChangedForSid(opt, sid)
        : true,
    );
  };

  modalMap.__hasInvalidActiveOptions = function () {
    return trackedPairs.some(
      ({ opt, sid }) =>
        Boolean(opt.isActive(sid)) &&
        typeof opt.isValid === 'function' &&
        !opt.isValid(sid),
    );
  };
}

function wrapMainMapNoOpSave(mapInstance) {
  if (!mapInstance || mapInstance.__tachyonMainNoOpSaveWrapped) return;
  const origMapSave =
    typeof mapInstance.save === 'function' ? mapInstance.save : null;
  if (!origMapSave) return;
  mapInstance.__tachyonMainNoOpSaveWrapped = true;

  const attachOptionParseGuard = (secObj) => {
    if (!secObj || !Array.isArray(secObj.children)) return;
    secObj.children.forEach((opt) => {
      if (!opt || opt.disable) return;
      if (opt.subsection) {
        attachOptionParseGuard(opt.subsection);
        return;
      }
      if (
        opt.__tachyonMainNoOpParseWrapped ||
        typeof opt.parse !== 'function'
      ) {
        return;
      }
      opt.__tachyonMainNoOpParseWrapped = true;
      const origOptParse = opt.parse;
      opt.parse = function (sid) {
        if (
          this.map?.__tachyonMainNoOpSaveActive &&
          !this.forcewrite &&
          typeof this.isActive === 'function' &&
          this.isActive(sid) &&
          (typeof this.isValid !== 'function' || this.isValid(sid)) &&
          typeof this.cfgvalue === 'function' &&
          typeof this.formvalue === 'function'
        ) {
          const cval = this.cfgvalue(sid);
          const fval = this.formvalue(sid);
          const uciKey = this.ucioption || this.option;
          const uciSid = this.ucisection || sid;
          const uciPkg =
            this.uciconfig ||
            this.section?.uciconfig ||
            this.map?.config ||
            UCI_PACKAGE;
          const storedSec =
            uciSid && uciPkg ? uci.state?.values?.[uciPkg]?.[uciSid] : null;
          const hasStoredOpt =
            storedSec != null &&
            Object.prototype.hasOwnProperty.call(storedSec, uciKey);
          const isRmemptyAtDefault =
            Boolean(this.rmempty || this.optional) &&
            this.default != null &&
            areModalFormValuesEqual(fval, this.default);
          if (
            (hasStoredOpt && areModalFormValuesEqual(fval, cval)) ||
            (!hasStoredOpt && isRmemptyAtDefault)
          ) {
            return Promise.resolve();
          }
        }
        return origOptParse.apply(this, arguments);
      };
    });
  };

  mapInstance.save = function (cb, silent) {
    if (Array.isArray(this.children)) {
      this.children.forEach((secObj) => attachOptionParseGuard(secObj));
    }
    this.__tachyonMainNoOpSaveActive = true;
    const clearActive = () => {
      this.__tachyonMainNoOpSaveActive = false;
    };
    const wrappedCb = (...args) => {
      clearActive();
      sanitizeUciDeletes();
      if (typeof cb === 'function') {
        return cb.apply(this, args);
      }
    };
    let res;
    try {
      res = origMapSave.call(this, wrappedCb, silent);
    } catch (err) {
      clearActive();
      throw err;
    }
    return Promise.resolve(res).finally(clearActive);
  };
}

function isRecoverableModalLoadError(err) {
  if (
    !err ||
    err instanceof TypeError ||
    err instanceof ReferenceError ||
    err instanceof SyntaxError
  ) {
    return false;
  }
  const msg = String(err.message || err || '');
  if (
    /uci\.(save|commit|apply)|save failed|commit failed|apply failed|access denied|permission denied|unauthorized/i.test(
      msg,
    )
  ) {
    return false;
  }
  return /no related rpc reply|rpc call|ubus|ipc|object not found|notfounderror|timeout|timed out|aborted|networkerror|fetch failed|-32000/i.test(
    msg,
  );
}

function configureGridSection(sectionRef, type, title, addTitle) {
  sectionRef.anonymous = false;
  sectionRef.addremove = true;
  sectionRef.sortable = true;
  sectionRef.rowcolors = true;
  sectionRef.nodescriptions = true;
  sectionRef.cfgsections = function () {
    return (uci.sections(this.map.config, this.sectiontype) || [])
      .map((s) => (s ? s['.name'] : null))
      .filter(Boolean);
  };
  const getDisplayLabel = (sid) =>
    type === 'section' || type === 'profile'
      ? uci.get(UCI_PACKAGE, sid, 'label') ||
        uci.get(UCI_PACKAGE, sid, 'name') ||
        sid
      : uci.get(UCI_PACKAGE, sid, 'name') ||
        uci.get(UCI_PACKAGE, sid, 'label') ||
        sid;
  sectionRef.modaltitle = function (section_id) {
    return section_id ? `${title}: ${getDisplayLabel(section_id)}` : addTitle;
  };
  sectionRef.sectiontitle = function (section_id) {
    return getDisplayLabel(section_id);
  };
  sectionRef.renderSectionAdd = function (extra_class) {
    return renderSectionAdd(sectionRef, extra_class);
  };

  const origAddModalOptions = Object.prototype.hasOwnProperty.call(
    sectionRef,
    'addModalOptions',
  )
    ? sectionRef.addModalOptions
    : null;
  sectionRef.addModalOptions = function (modalSection, section_id, ev) {
    if (modalSection) {
      const origLoadChildren = modalSection.loadChildren;
      if (
        typeof origLoadChildren === 'function' &&
        !modalSection.__tachyonLoadChildrenGuarded
      ) {
        modalSection.__tachyonLoadChildrenGuarded = true;
        modalSection.loadChildren = function (...args) {
          const sectionId = args[0] !== undefined ? args[0] : section_id;
          const patched = [];
          if (Array.isArray(this.children)) {
            for (let i = 0; i < this.children.length; i += 1) {
              const child = this.children[i];
              if (!child || child.disable || typeof child.load !== 'function') {
                continue;
              }
              const origChildLoad = child.load;
              patched.push({ child, origChildLoad });
              child.load = function (...childArgs) {
                const targetSid =
                  childArgs.length > 0 ? childArgs[0] : sectionId;
                const fallbackValue = () =>
                  typeof this.cfgvalue === 'function'
                    ? this.cfgvalue(targetSid)
                    : null;
                try {
                  return Promise.resolve(
                    origChildLoad.apply(this, childArgs),
                  ).catch((loadErr) => {
                    if (!isRecoverableModalLoadError(loadErr)) {
                      return Promise.reject(loadErr);
                    }
                    console.warn(
                      `[tachyon] option load fallback for ${String(this.option || i)}:`,
                      loadErr,
                    );
                    return fallbackValue();
                  });
                } catch (syncErr) {
                  if (!isRecoverableModalLoadError(syncErr)) {
                    return Promise.reject(syncErr);
                  }
                  console.warn(
                    `[tachyon] option load fallback for ${String(this.option || i)}:`,
                    syncErr,
                  );
                  return Promise.resolve(fallbackValue());
                }
              };
            }
          }
          const restoreChildren = () => {
            for (const entry of patched) {
              entry.child.load = entry.origChildLoad;
            }
          };
          try {
            return Promise.resolve(origLoadChildren.apply(this, args)).finally(
              restoreChildren,
            );
          } catch (err) {
            restoreChildren();
            return Promise.reject(err);
          }
        };
      }

      const modalMap = modalSection.map;
      if (
        modalMap &&
        typeof modalMap.load === 'function' &&
        !modalMap.__tachyonMapLoadGuarded
      ) {
        modalMap.__tachyonMapLoadGuarded = true;
        const origMapLoad = modalMap.load;
        modalMap.load = function (...args) {
          return Promise.resolve(origMapLoad.apply(this, args)).catch(
            (mapErr) => {
              if (
                this.__tachyonSaving ||
                !isRecoverableModalLoadError(mapErr)
              ) {
                return Promise.reject(mapErr);
              }
              console.warn('[tachyon] modal map load fallback:', mapErr);
              if (typeof modalSection.loadChildren === 'function') {
                const targetSid = args[0] !== undefined ? args[0] : section_id;
                return modalSection.loadChildren(targetSid);
              }
              return typeof this.loadChildren === 'function'
                ? this.loadChildren(...args)
                : Promise.resolve();
            },
          );
        };
      }
    }

    if (origAddModalOptions) {
      return origAddModalOptions.apply(this, arguments);
    }
    return form.GridSection.prototype.addModalOptions.apply(this, arguments);
  };

  if (!Object.prototype.hasOwnProperty.call(sectionRef, 'load')) {
    sectionRef.load = function () {
      const sectionIds = this.cfgsections();
      const tasks = [];
      for (let i = 0; i < sectionIds.length; i += 1) {
        const sectionId = sectionIds[i];
        for (let j = 0; j < this.children.length; j += 1) {
          const option = this.children[j];
          if (option.disable || option.modalonly) {
            continue;
          }
          tasks.push(
            Promise.resolve(option.load.call(option, sectionId))
              .then((value) => {
                option.cfgvalue(
                  sectionId,
                  value !== undefined && value !== null
                    ? value
                    : option.default,
                );
              })
              .catch(() => null),
          );
        }
      }
      return Promise.all(tasks);
    };
  }

  const balancerSettingsBackupBySection = new Map();

  const origMoreModal = Object.prototype.hasOwnProperty.call(
    sectionRef,
    'renderMoreOptionsModal',
  )
    ? sectionRef.renderMoreOptionsModal
    : null;
  sectionRef.renderMoreOptionsModal = function (section_id) {
    const rawSid =
      typeof section_id === 'string' && section_id
        ? uci.resolveSID?.(UCI_PACKAGE, section_id) || section_id
        : null;
    if (type === 'section' && rawSid) {
      const existingBalSettings = uci.get(
        UCI_PACKAGE,
        rawSid,
        'balancer_settings',
      );
      balancerSettingsBackupBySection.set(
        rawSid,
        existingBalSettings === undefined ? null : existingBalSettings,
      );
    }
    const prevNode =
      typeof this.getPreviousModalMap === 'function'
        ? this.getPreviousModalMap()
        : null;
    const prevMap = prevNode ? dom.findClassInstance(prevNode) : this.map;
    const isExistingSection = Boolean(
      rawSid &&
        prevMap?.addedSection !== rawSid &&
        this.map?.addedSection !== rawSid &&
        !uci.state?.creates?.[UCI_PACKAGE]?.[rawSid] &&
        uci.state?.values?.[UCI_PACKAGE]?.[rawSid],
    );

    const res = origMoreModal
      ? origMoreModal.apply(this, arguments)
      : form.GridSection.prototype.renderMoreOptionsModal.apply(
          this,
          arguments,
        );
    return Promise.resolve(res)
      .then((r) => {
        if (isExistingSection) {
          const mapNode =
            typeof this.getActiveModalMap === 'function'
              ? this.getActiveModalMap()
              : null;
          const modalMap = mapNode ? dom.findClassInstance(mapNode) : null;
          const targetSid =
            modalMap?.section || modalMap?.children?.[0]?.section || rawSid;
          if (modalMap && targetSid) {
            attachModalNoOpParseGuard(modalMap, targetSid);
          }
        }
        return r;
      })
      .catch((err) => {
        if (typeof ui !== 'undefined' && typeof ui.hideModal === 'function') {
          ui.hideModal();
        }
        if (
          typeof ui !== 'undefined' &&
          typeof ui.addNotification === 'function' &&
          err
        ) {
          ui.addNotification(
            null,
            E('p', {}, String(err.message || err)),
            'warning',
          );
        }
        return null;
      })
      .finally(() => {
        if (typeof sectionRef._refreshStudioDeck === 'function') {
          window.setTimeout(() => sectionRef._refreshStudioDeck(), 80);
        }
      });
  };

  const origModalSave = Object.prototype.hasOwnProperty.call(
    sectionRef,
    'handleModalSave',
  )
    ? sectionRef.handleModalSave
    : null;
  sectionRef.handleModalSave = function (modalMap, ev) {
    const modalRoot =
      typeof this.getActiveModalMap === 'function'
        ? this.getActiveModalMap()
        : null;
    if (modalRoot && typeof modalRoot.querySelectorAll === 'function') {
      modalRoot
        .querySelectorAll('.cbi-dynlist .add-item > input[type="text"]')
        .forEach((inp) => {
          if (!inp || inp.disabled || !String(inp.value || '').trim()) return;
          const addRow = inp.closest('.add-item');
          const addBtn = addRow
            ? addRow.querySelector('.cbi-button-add, .btn')
            : null;
          if (addBtn && typeof addBtn.click === 'function') {
            addBtn.click();
          }
        });
    }

    const targetMap =
      modalMap || (modalRoot ? dom.findClassInstance(modalRoot) : null);

    const targetSectionId =
      targetMap?.section || targetMap?.children?.[0]?.section;

    sanitizeUciDeletes(targetSectionId);

    if (
      !origModalSave &&
      targetMap &&
      typeof targetMap.__hasAnyModalChanges === 'function'
    ) {
      if (typeof targetMap.checkDepends === 'function') {
        targetMap.checkDepends();
      }
      const hasInvalid =
        typeof targetMap.__hasInvalidActiveOptions === 'function' &&
        targetMap.__hasInvalidActiveOptions();
      if (!hasInvalid && !targetMap.__hasAnyModalChanges()) {
        return Promise.resolve(
          this.handleModalCancel(targetMap, ev, true),
        ).finally(() => {
          if (typeof sectionRef._refreshStudioDeck === 'function') {
            sectionRef._refreshStudioDeck();
          }
        });
      }
    }

    const origCallDelete =
      typeof uci !== 'undefined' && typeof uci.callDelete === 'function'
        ? uci.callDelete
        : null;
    if (origCallDelete) {
      uci.callDelete = function (config, sectionName) {
        if (config === UCI_PACKAGE) {
          const creates = uci.state?.creates?.[UCI_PACKAGE];
          const values = uci.state?.values?.[UCI_PACKAGE];
          if (creates?.[sectionName] || !values?.[sectionName]) {
            return Promise.resolve(0);
          }
        }
        return origCallDelete.apply(this, arguments).catch((err) => {
          const msg = typeof err?.message === 'string' ? err.message : '';
          const coded = /\bubus code \d+\b/.test(msg);
          if (
            config === UCI_PACKAGE &&
            (/\bubus code 4\b/.test(msg) ||
              (!coded &&
                (msg.includes('Ресурс не найден') ||
                  msg.includes('Not found'))))
          ) {
            return 0;
          }
          return Promise.reject(err);
        });
      };
    }

    const beforeUciSave = () => {
      sanitizeUciDeletes(targetSectionId);
    };

    const showModalSaveError = (err) => {
      const errText = err
        ? String(err.message || err)
        : _('Failed to save changes.');
      if (
        typeof console !== 'undefined' &&
        typeof console.error === 'function'
      ) {
        console.error('[tachyon] modal save failed:', err);
      }
      const modalEl =
        typeof document !== 'undefined'
          ? document.querySelector('#modal_overlay .cbi-modal, .cbi-modal')
          : null;
      if (modalEl) {
        const prevBanner = modalEl.querySelector('.tachyon-modal-save-error');
        if (prevBanner) prevBanner.remove();
        const errBanner = E(
          'div',
          {
            class: 'alert-message danger tachyon-modal-save-error',
            style:
              'margin:10px 0;padding:10px 14px;border-radius:8px;display:flex;align-items:flex-start;justify-content:space-between;gap:10px;font-size:13px;',
          },
          [
            E(
              'div',
              { style: 'white-space:pre-wrap;word-break:break-word;' },
              errText,
            ),
            E(
              'button',
              {
                type: 'button',
                class: 'btn cbi-button',
                style: 'padding:2px 8px;min-height:24px;font-size:11px;',
                click: (e) => {
                  e.preventDefault();
                  errBanner.remove();
                },
              },
              '✕',
            ),
          ],
        );
        let footerEl = null;
        try {
          footerEl = modalEl.querySelector(
            ':scope > .button-row, :scope > .right',
          );
        } catch (_selErr) {
          footerEl = null;
        }
        if (!footerEl) {
          footerEl = modalEl.querySelector('.button-row, .right');
        }
        if (footerEl && footerEl.parentNode) {
          footerEl.parentNode.insertBefore(errBanner, footerEl);
        } else {
          modalEl.appendChild(errBanner);
        }
        const clearOnEdit = () => {
          if (errBanner.isConnected) errBanner.remove();
          modalEl.removeEventListener('input', clearOnEdit);
          modalEl.removeEventListener('change', clearOnEdit);
        };
        modalEl.addEventListener('input', clearOnEdit);
        modalEl.addEventListener('change', clearOnEdit);

        const invalidField = modalEl.querySelector(
          '.cbi-value-error, .cbi-input-invalid, .tachyon-duplicate-chip',
        );
        if (invalidField && typeof invalidField.closest === 'function') {
          const tabPane = invalidField.closest('[data-tab]');
          if (tabPane) {
            const tabName = tabPane.getAttribute('data-tab');
            const tabLink = modalEl.querySelector(
              `.cbi-tabmenu li[data-tab="${tabName}"] a`,
            );
            if (tabLink && typeof (tabLink as any).click === 'function') {
              (tabLink as any).click();
            }
          }
          if (typeof invalidField.scrollIntoView === 'function') {
            invalidField.scrollIntoView({
              behavior: 'smooth',
              block: 'center',
            });
          }
        } else if (typeof errBanner.scrollIntoView === 'function') {
          errBanner.scrollIntoView({
            behavior: 'smooth',
            block: 'nearest',
          });
        }
        return;
      }
      if (
        typeof ui !== 'undefined' &&
        typeof ui.addNotification === 'function'
      ) {
        ui.addNotification(null, E('p', {}, errText), 'danger');
      }
    };

    let saveSucceeded = false;
    let res;
    if (targetMap) {
      targetMap.__tachyonSaving = true;
    }
    if (origModalSave) {
      try {
        res = Promise.resolve(origModalSave.apply(this, arguments))
          .then((r) => {
            if (r === false) {
              return r;
            }
            return persistSavedGridChanges(sectionRef, targetSectionId).then(
              () => {
                saveSucceeded = true;
                return r;
              },
            );
          })
          .catch((err) => {
            showModalSaveError(err);
          });
      } catch (e) {
        showModalSaveError(e);
        res = Promise.resolve();
      }
    } else if (!targetMap) {
      res = Promise.resolve();
    } else {
      let saveTasks;
      try {
        saveTasks = targetMap.save(beforeUciSave, true);
      } catch (e) {
        if (origCallDelete) {
          uci.callDelete = origCallDelete;
        }
        showModalSaveError(e);
        res = Promise.resolve();
      }

      if (saveTasks) {
        saveTasks = Promise.resolve(saveTasks)
          .then(() => persistSavedGridChanges(sectionRef, targetSectionId))
          .then(() => {
            saveSucceeded = true;
            let reloadChain = Promise.resolve();
            let curr = targetMap;
            while (curr.parent) {
              curr = curr.parent;
              const parentMap = curr;
              reloadChain = reloadChain
                .then(() =>
                  typeof parentMap.load === 'function'
                    ? parentMap.load()
                    : null,
                )
                .then(() =>
                  typeof parentMap.reset === 'function'
                    ? parentMap.reset()
                    : null,
                )
                .catch(() => null);
            }
            return reloadChain;
          });

        res = saveTasks
          .then(() => this.handleModalCancel(targetMap, ev, true))
          .catch((err) => {
            showModalSaveError(err);
          });
      }
    }

    return Promise.resolve(res).finally(() => {
      if (targetMap) {
        targetMap.__tachyonSaving = false;
      }
      if (origCallDelete) {
        uci.callDelete = origCallDelete;
      }
    });
  };

  const origModalCancel = sectionRef.handleModalCancel;
  sectionRef.handleModalCancel = function (modalMap, _ev, isSaving) {
    const targetMap =
      modalMap ||
      (typeof this.getActiveModalMap === 'function'
        ? dom.findClassInstance(this.getActiveModalMap())
        : null);
    const targetSid =
      targetMap?.section || targetMap?.children?.[0]?.section || null;
    if (
      type === 'section' &&
      targetSid &&
      balancerSettingsBackupBySection.has(targetSid)
    ) {
      if (!isSaving) {
        const backup = balancerSettingsBackupBySection.get(targetSid);
        if (backup === null || backup === undefined) {
          uci.unset(UCI_PACKAGE, targetSid, 'balancer_settings');
        } else {
          uci.set(UCI_PACKAGE, targetSid, 'balancer_settings', backup);
        }
      }
      balancerSettingsBackupBySection.delete(targetSid);
    }
    if (targetMap && typeof targetMap.__clearModalNoOpGuards === 'function') {
      targetMap.__clearModalNoOpGuards();
    }
    const res = origModalCancel
      ? origModalCancel.apply(this, arguments)
      : form.GridSection.prototype.handleModalCancel.apply(this, arguments);
    return Promise.resolve(res).finally(() => {
      if (typeof sectionRef._refreshStudioDeck === 'function') {
        window.setTimeout(() => sectionRef._refreshStudioDeck(), 80);
      }
    });
  };

  const origRemove = sectionRef.remove;
  sectionRef.remove = function (section_id) {
    if (
      type === 'section' &&
      section &&
      typeof section.cascadeDeleteSection === 'function'
    ) {
      section.cascadeDeleteSection(section_id);
    }
    if (origRemove) {
      return origRemove.apply(this, arguments);
    }
    if (typeof form.GridSection.prototype.remove === 'function') {
      return form.GridSection.prototype.remove.apply(this, arguments);
    }
    return uci.remove(UCI_PACKAGE, section_id);
  };

  if (type === 'section') {
    const origAdd = sectionRef.handleAdd;
    sectionRef.handleAdd = function (ev, name) {
      let sectionName =
        typeof name === 'string' && name.trim() ? name.trim() : null;
      if (!sectionName && ev && ev.target) {
        const container = ev.target.closest
          ? ev.target.closest('.cbi-section-create')
          : null;
        const input = container
          ? container.querySelector('.cbi-section-create-name')
          : this.map
            ? document.querySelector('.cbi-section-create-name')
            : null;
        if (input && input.value) {
          sectionName = input.value.trim();
        }
      }
      if (
        sectionName &&
        section &&
        typeof section.cascadeDeleteSection === 'function'
      ) {
        section.cascadeDeleteSection(sectionName);
      }
      return origAdd
        ? origAdd.apply(this, arguments)
        : form.GridSection.prototype.handleAdd.apply(this, arguments);
    };
  }

  sectionRef.renderRowActions = function (section_id) {
    const els = form.TableSection.prototype.renderRowActions.call(
      this,
      section_id,
      getRuleEditButtonText(),
    );

    if (type === 'section') {
      const btn = E(
        'button',
        {
          type: 'button',
          class: 'btn cbi-button cbi-button-action',
          title: _('Rules'),
          click: function (ev) {
            ev.preventDefault();
            ev.stopPropagation();
            section.showSectionRulesModal(section_id);
          },
        },
        _('Rules'),
      );

      const cloneBtn = E(
        'button',
        {
          type: 'button',
          class: 'btn cbi-button cbi-button-action',
          title: _('Clone'),
          'aria-label': _('Clone'),
          style:
            'display: inline-flex; align-items: center; justify-content: center; padding: 4px 8px;',
          click: function (ev) {
            ev.preventDefault();
            ev.stopPropagation();
            const newId = section.cloneSection(section_id);
            if (newId) {
              Promise.resolve(
                typeof sectionRef.map.reset === 'function'
                  ? sectionRef.map.reset()
                  : sectionRef.map
                      .load()
                      .then(() =>
                        typeof sectionRef.map.renderContents === 'function'
                          ? sectionRef.map.renderContents()
                          : sectionRef.map.render(),
                      ),
              ).catch(() => null);
              ui.addNotification(
                null,
                E('p', {}, _('Section cloned') + `: ${newId}`),
                'info',
              );
            }
          },
        },
        createCloneIcon(),
      );

      if (els && els.lastElementChild) {
        const div = els.lastElementChild;
        const editBtn = div.querySelector('.cbi-button-edit');
        if (editBtn) {
          div.insertBefore(btn, editBtn);
          div.insertBefore(cloneBtn, editBtn);
          btn.style.marginRight = '5px';
          cloneBtn.style.marginRight = '5px';
        } else {
          div.appendChild(btn);
          div.appendChild(cloneBtn);
        }
      }
    }

    return els;
  };
}

let preloadedUiCapabilitiesResponsePromise = null;

const EntryPoint = {
  load() {
    // Pre-load UCI, UI capabilities, and LuCI network device cache in parallel
    // so render() does not stall on a sequential 3-step RPC waterfall.
    if (
      main.TachyonShellMethods &&
      typeof main.TachyonShellMethods.getUiCapabilities === 'function'
    ) {
      preloadedUiCapabilitiesResponsePromise = Promise.resolve(
        main.TachyonShellMethods.getUiCapabilities(),
      ).catch(() => null);
    }
    if (typeof network !== 'undefined') {
      if (typeof network.getDevices === 'function') {
        network.getDevices().catch(() => null);
      }
      if (typeof network.getNetworks === 'function') {
        network.getNetworks().catch(() => null);
      }
    }
    return uci.load([UCI_PACKAGE]);
  },
  async render() {
    main.injectGlobalStyles();
    // Password managers treat any page holding a password field as a login
    // form and offer to store the neighbouring text inputs as the username.
    main.applyAutofillProtection();
    const uiCapabilities = {
      loaded: false,
      tachyonCoreTailscale: true,
      i18nRuInstalled: true,
      luciLang:
        typeof L !== 'undefined' &&
        typeof L?.env?.lang === 'string' &&
        L.env.lang.trim() &&
        L.env.lang.trim().toLowerCase() !== 'auto'
          ? L.env.lang.trim()
          : typeof document !== 'undefined' &&
              typeof document.documentElement?.lang === 'string' &&
              document.documentElement.lang.trim() &&
              document.documentElement.lang.trim().toLowerCase() !== 'auto'
            ? document.documentElement.lang.trim()
            : 'auto',
      serverInboundsEnabledCount: -1,
      edition: null,
      tachyonEdition:
        typeof main.getBuildEdition === 'function'
          ? main.getBuildEdition()
          : 'full',
    };
    let uiCapabilitiesPromise = null;
    let serverSectionRef = null;

    const hasEditionFeature = (feature) =>
      typeof main.hasEditionFeature !== 'function' ||
      main.hasEditionFeature(feature, uiCapabilities.edition);

    const applyUiCapabilities = function () {
      if (serverSectionRef && typeof server !== 'undefined') {
        server.applyServerCapabilities(serverSectionRef, uiCapabilities);
      }

      if (typeof window !== 'undefined') {
        window.dispatchEvent(
          new CustomEvent(main.TACHYON_ACTION_PROVIDERS_AVAILABILITY_EVENT, {
            detail: {},
          }),
        );
      }

      if (main.store && typeof main.store.set === 'function') {
        const currentSystemInfo = main.store.get().diagnosticsSystemInfo;
        main.store.set({
          diagnosticsSystemInfo: {
            ...currentSystemInfo,
            providerInfoLoaded: true,
            tachyon_core_tailscale: uiCapabilities.tachyonCoreTailscale ? 1 : 0,
            server_inbounds_enabled_count:
              uiCapabilities.serverInboundsEnabledCount,
            tachyon_edition: uiCapabilities.tachyonEdition,
            ...(uiCapabilities.edition
              ? { edition_capabilities: uiCapabilities.edition }
              : {}),
          },
        });
      }

      if (typeof main.mountLanguageSelector === 'function') {
        const langSlot =
          typeof document !== 'undefined'
            ? document.querySelector('.tachyon-topbar__lang-slot')
            : null;
        main.mountLanguageSelector(uiCapabilities, langSlot || undefined);
      }
    };

    const updateUiCapabilities = function (data) {
      uiCapabilities.loaded = true;
      uiCapabilities.keeneticPolicies = data?.keenetic_policies === true;
      uiCapabilities.keeneticEbpfSupported = data?.keenetic_ebpf_supported;
      uiCapabilities.tachyonCoreTailscale =
        typeof data?.tachyon_core_tailscale === 'undefined'
          ? true
          : Boolean(Number(data.tachyon_core_tailscale) === 1);
      if (typeof data?.i18n_ru_installed !== 'undefined') {
        uiCapabilities.i18nRuInstalled = Boolean(
          Number(data.i18n_ru_installed) === 1,
        );
      }
      if (
        typeof data?.luci_lang === 'string' &&
        data.luci_lang.trim() &&
        data.luci_lang.trim().toLowerCase() !== 'auto'
      ) {
        uiCapabilities.luciLang = data.luci_lang.trim();
      }
      if (data?.ui_prefs && typeof data.ui_prefs === 'object') {
        if (typeof main.hydrateRouterUiPrefs === 'function') {
          main.hydrateRouterUiPrefs(data.ui_prefs);
        } else {
          (globalThis as any).__tachyonUiPrefs = {
            ...((globalThis as any).__tachyonUiPrefs || {}),
            ...(data.ui_prefs || {}),
            studio_views: {
              ...((globalThis as any).__tachyonUiPrefs?.studio_views || {}),
              ...(data.ui_prefs.studio_views || {}),
            },
          };
        }
        if (
          data.ui_prefs.dashboard_layout &&
          typeof data.ui_prefs.dashboard_layout === 'object' &&
          typeof main.syncDashboardLayoutFromRouterPrefs === 'function'
        ) {
          main.syncDashboardLayoutFromRouterPrefs(
            data.ui_prefs.dashboard_layout,
          );
        }
      }
      const serverInboundsEnabledCount =
        typeof data?.server_inbounds_enabled_count !== 'undefined'
          ? Number(data.server_inbounds_enabled_count)
          : -1;
      uiCapabilities.serverInboundsEnabledCount = Number.isFinite(
        serverInboundsEnabledCount,
      )
        ? serverInboundsEnabledCount
        : -1;
      if (data?.edition && typeof data.edition === 'object') {
        uiCapabilities.edition = data.edition;
      }
      if (
        typeof data?.tachyon_edition === 'string' &&
        data.tachyon_edition.trim()
      ) {
        uiCapabilities.tachyonEdition =
          data.tachyon_edition.trim().toLowerCase() === 'light'
            ? 'light'
            : 'full';
      } else if (uiCapabilities.edition?.edition) {
        uiCapabilities.tachyonEdition =
          String(uiCapabilities.edition.edition).toLowerCase() === 'light'
            ? 'light'
            : 'full';
      }

      applyUiCapabilities();

      return uiCapabilities;
    };

    const applyUiState = function (data) {
      const result = updateUiCapabilities(data?.capabilities || data || {});

      if (typeof main.applyUiStateToStore === 'function' && data?.service) {
        main.applyUiStateToStore(data);
      } else if (
        main.store &&
        typeof main.store.set === 'function' &&
        data?.service
      ) {
        main.store.set({
          servicesInfoWidget: {
            loading: false,
            failed: false,
            data: {
              tachyonCore: Number(data.service.tachyon_core?.running) || 0,
              tachyonRunning: Number(data.service.tachyon?.running) || 0,
              tachyonEnabled: Number(data.service.tachyon?.enabled) || 0,
              tachyonStatus: data.service.tachyon?.status || '',
            },
          },
        });
      }

      return result;
    };

    const loadFallbackUiCapabilities = function () {
      return Promise.allSettled([
        main.TachyonShellMethods.getServerCapabilities(),
        main.TachyonShellMethods.checkInboundsConfig(),
      ]).then(([serverCapabilitiesResult, inboundsConfigResult]) => {
        const serverCapabilities =
          serverCapabilitiesResult.status === 'fulfilled'
            ? serverCapabilitiesResult.value
            : null;
        const inboundsConfig =
          inboundsConfigResult.status === 'fulfilled'
            ? inboundsConfigResult.value
            : null;

        return updateUiCapabilities({
          keenetic_policies: serverCapabilities?.data?.keenetic_policies,
          keenetic_ebpf_supported:
            serverCapabilities?.data?.keenetic_ebpf_supported,
          tachyon_core_tailscale:
            !serverCapabilities?.success ||
            typeof serverCapabilities.data?.tachyon_core_tailscale ===
              'undefined' ||
            Number(serverCapabilities.data?.tachyon_core_tailscale) === 1
              ? 1
              : 0,
          server_inbounds_enabled_count:
            inboundsConfig?.success &&
            typeof inboundsConfig.data?.enabled_count !== 'undefined'
              ? inboundsConfig.data.enabled_count
              : -1,
        });
      });
    };

    const loadUiCapabilities = function () {
      if (uiCapabilities.loaded) {
        return Promise.resolve(uiCapabilities);
      }

      if (uiCapabilitiesPromise) {
        return uiCapabilitiesPromise;
      }

      const initialRequest = preloadedUiCapabilitiesResponsePromise
        ? preloadedUiCapabilitiesResponsePromise
        : main.TachyonShellMethods.getUiCapabilities();
      preloadedUiCapabilitiesResponsePromise = null;

      uiCapabilitiesPromise = initialRequest
        .then((response) => {
          if (!response?.success) {
            throw new Error('UI capabilities request failed');
          }

          return updateUiCapabilities(response.data);
        })
        .catch((error) => {
          console.warn('Failed to load Tachyon UI capabilities', error);
          return main.TachyonShellMethods.getUiState()
            .then((response) => {
              if (!response?.success) {
                throw new Error('UI state request failed');
              }

              return applyUiState(response.data);
            })
            .catch((fallbackError) => {
              console.warn('Failed to load Tachyon UI state', fallbackError);
              return loadFallbackUiCapabilities();
            });
        })
        .finally(() => {
          uiCapabilitiesPromise = null;
        });

      return uiCapabilitiesPromise;
    };
    const tachyonMap = new form.Map(
      UCI_PACKAGE,
      _('Tachyon Settings'),
      _('Configuration for Tachyon service'),
    );
    tachyonMap.tabbed = true;
    wrapMainMapNoOpSave(tachyonMap);
    if (typeof globalThis !== 'undefined') {
      (globalThis as any).__tachyonMapInstance = tachyonMap;
    }
    let initialUciLoaded = Boolean(uci.state?.values?.[UCI_PACKAGE]);
    tachyonMap.load = function () {
      const self = this;
      const loadPromise =
        initialUciLoaded && uci.state?.values?.[self.config]
          ? Promise.resolve()
          : uci.load(self.config);
      initialUciLoaded = false;
      return loadPromise.then(() => {
        if (!uci.get(self.config, 'settings')) {
          uci.add(self.config, 'settings', 'settings');
        }
        if (hasEditionFeature('tg_bot') && !uci.get(self.config, 'telegram')) {
          uci.add(self.config, 'telegram', 'telegram');
        }
        if (
          hasEditionFeature('parental') &&
          !uci.get(self.config, 'guest_mode')
        ) {
          uci.add(self.config, 'guest_mode', 'guest_mode');
        }
        // Sync any section outbound connections & child urltest/priority_group items into outbound_source / balancer sections
        // only when modular_entities_v1 migration has not run yet; otherwise prune dangling references.
        try {
          const toArr = (v) =>
            Array.isArray(v)
              ? v.map((x) => String(x).trim()).filter(Boolean)
              : v
                ? String(v)
                    .trim()
                    .split(/[\s,]+/)
                    .filter(Boolean)
                : [];
          const toRawArr = (v) =>
            Array.isArray(v)
              ? v.map((x) => String(x).trim()).filter(Boolean)
              : v
                ? [String(v).trim()].filter(Boolean)
                : [];
          const stripPrefix = (tok) => String(tok || '').replace(/^[+!-]/, '');
          const appliedMigrations = toArr(
            uci.get(self.config, 'settings', 'applied_migrations'),
          );
          const alreadyMigrated =
            appliedMigrations.includes('modular_entities_v1') ||
            (uci.sections(self.config, 'outbound_source') || []).length > 0 ||
            (uci.sections(self.config, 'condition') || []).length > 0 ||
            (uci.sections(self.config, 'balancer') || []).length > 0;

          const ensureSourceRef = (secName, srcId) => {
            const cur = toArr(
              uci.get(self.config, secName, 'outbound_source_refs'),
            );
            if (!cur.includes(srcId)) {
              uci.set(self.config, secName, 'outbound_source_refs', [
                ...cur,
                srcId,
              ]);
            }
          };
          const singleProtoActions = [
            'anytls',
            'naive',
            'mieru',
            'snell',
            'masque',
            'tewfai',
            'csqtt',
            'wdtt',
            'trusttunnel',
            'openconnect',
            'shadowtls',
            'warp',
            'openvpn',
            'tailscale',
            'tor',
            'desync',
          ];
          const awgFieldKeys = [
            'awg_private_key',
            'awg_server_address',
            'awg_server_port',
            'awg_peer_public_key',
            'awg_preshared_key',
            'awg_local_address',
            'awg_mtu',
            'awg_jc',
            'awg_jmin',
            'awg_jmax',
            'awg_s1',
            'awg_s2',
            'awg_s3',
            'awg_s4',
            'awg_h1',
            'awg_h2',
            'awg_h3',
            'awg_h4',
            'awg_i1',
            'awg_i2',
            'awg_i3',
            'awg_i4',
            'awg_i5',
            'awg_j1',
            'awg_j2',
            'awg_j3',
            'awg_itime',
            'awg_version',
            'awg_header_protection_key',
            'awg_content_padding_addition',
            'awg_rekey_after_time',
            'awg_rekey_timeout',
            'awg_reject_after_time',
            'awg_keepalive_timeout',
            'awg_max_handshake_attempts',
            'awg_random_trailers',
            'awg_disable_cookies',
            'awg_reserved',
            'awg_persistent_keepalive',
          ];

          (uci.sections(self.config, 'section') || []).forEach((sec) => {
            if (!sec) return;
            const sname = sec['.name'];
            if (!sname) return;
            const safeSname = String(sname).replace(/[^A-Za-z0-9_]/g, '_');
            const dispName = sec.name || sec.label || sname;
            const sAct = (sec.action || 'connection').toLowerCase();

            if (!alreadyMigrated && sec.access_token) {
              const fid = `src_fptn_${safeSname}`;
              if (!uci.get(self.config, fid)) {
                uci.add(self.config, 'outbound_source', fid);
                uci.set(self.config, fid, 'enabled', '1');
                uci.set(self.config, fid, 'name', dispName);
                uci.set(self.config, fid, 'source_type', 'fptn');
                uci.set(self.config, fid, 'access_token', sec.access_token);
              }
              ensureSourceRef(sname, fid);
            }

            if (!alreadyMigrated) {
              const links = Array.from(
                new Set([
                  ...toArr(sec.selector_proxy_links),
                  ...toArr(sec.proxy_links),
                  ...String(sec.selector_proxy_links_text || '')
                    .split(/\r?\n/)
                    .map((s) => s.trim())
                    .filter(Boolean),
                  ...String(sec.proxy_links_text || '')
                    .split(/\r?\n/)
                    .map((s) => s.trim())
                    .filter(Boolean),
                ]),
              );
              if (links.length) {
                const lid = `src_links_${safeSname}`;
                if (!uci.get(self.config, lid)) {
                  uci.add(self.config, 'outbound_source', lid);
                  uci.set(self.config, lid, 'enabled', '1');
                  uci.set(self.config, lid, 'name', `${dispName} (Links)`);
                  uci.set(self.config, lid, 'source_type', 'proxy_links');
                  uci.set(self.config, lid, 'proxy_links', links);
                }
                ensureSourceRef(sname, lid);
              }
            }

            const amn = toRawArr(
              sec.selector_amnezia_configs || sec.amnezia_configs,
            );
            if (!alreadyMigrated && (amn.length || sec.amnezia_conf_text)) {
              const aid = `src_amnezia_${safeSname}`;
              if (!uci.get(self.config, aid)) {
                uci.add(self.config, 'outbound_source', aid);
                uci.set(self.config, aid, 'enabled', '1');
                uci.set(self.config, aid, 'name', `${dispName} (Amnezia)`);
                uci.set(self.config, aid, 'source_type', 'amnezia_config');
                if (amn.length)
                  uci.set(self.config, aid, 'amnezia_configs', amn);
                if (sec.amnezia_conf_text) {
                  uci.set(
                    self.config,
                    aid,
                    'amnezia_conf_text',
                    sec.amnezia_conf_text,
                  );
                }
              }
              ensureSourceRef(sname, aid);
            }

            const hasAwgInline = Boolean(
              sec.awg_private_key && sec.awg_server_address,
            );
            if (!alreadyMigrated && hasAwgInline) {
              const wid = `src_awg_${safeSname}`;
              if (!uci.get(self.config, wid)) {
                uci.add(self.config, 'outbound_source', wid);
                uci.set(self.config, wid, 'enabled', '1');
                uci.set(self.config, wid, 'name', `${dispName} (AWG)`);
                uci.set(self.config, wid, 'source_type', 'awg');
                awgFieldKeys.forEach((k) => {
                  if (sec[k]) uci.set(self.config, wid, k, sec[k]);
                });
              }
              ensureSourceRef(sname, wid);
            }

            if (!alreadyMigrated && singleProtoActions.includes(sAct)) {
              const pid = `src_${sAct}_${safeSname}`;
              if (!uci.get(self.config, pid)) {
                uci.add(self.config, 'outbound_source', pid);
                uci.set(self.config, pid, 'enabled', '1');
                uci.set(self.config, pid, 'name', dispName);
                uci.set(self.config, pid, 'source_type', sAct);
                Object.keys(sec).forEach((k) => {
                  if (
                    k.startsWith(`${sAct}_`) ||
                    (sAct === 'warp' && k.startsWith('awg_')) ||
                    (sAct === 'wdtt' &&
                      (k.startsWith('warp_flow_') ||
                        k === 'peer' ||
                        k === 'password' ||
                        k === 'qwdtt_mode'))
                  ) {
                    if (
                      sec[k] !== undefined &&
                      sec[k] !== null &&
                      sec[k] !== ''
                    ) {
                      uci.set(self.config, pid, k, sec[k]);
                    }
                  }
                });
              }
              ensureSourceRef(sname, pid);
            }
          });

          if (!alreadyMigrated) {
            const existingBalancers =
              uci.sections(self.config, 'balancer') || [];
            (uci.sections(self.config, 'urltest') || []).forEach((ut, idx) => {
              if (!ut) return;
              const parentSec = ut.section;
              const utName = ut.name || ut['.name'] || `urltest_${idx + 1}`;
              if (!parentSec) return;
              const safeSuffix = String(utName).replace(/[^A-Za-z0-9_]/g, '_');
              const balId = `bal_${parentSec}_${safeSuffix || idx + 1}`;
              const found = existingBalancers.find(
                (b) =>
                  b &&
                  (b['.name'] === balId ||
                    (b.name === utName &&
                      toArr(
                        uci.get(self.config, parentSec, 'balancer_refs'),
                      ).includes(b['.name']))),
              );
              if (!found && !uci.get(self.config, balId)) {
                uci.add(self.config, 'balancer', balId);
                uci.set(self.config, balId, 'enabled', '1');
                uci.set(self.config, balId, 'balancer_type', 'urltest');
                uci.set(self.config, balId, 'name', utName);
                [
                  'testing_url',
                  'check_interval',
                  'tolerance',
                  'idle_timeout',
                  'interrupt_exist_connections',
                  'pin_dashboard',
                  'filter_mode',
                  'include_countries',
                  'exclude_countries',
                  'include_regex',
                  'exclude_regex',
                  'include_outbounds',
                  'exclude_outbounds',
                ].forEach((k) => {
                  if (ut[k] !== undefined && ut[k] !== null && ut[k] !== '') {
                    uci.set(self.config, balId, k, ut[k]);
                  }
                });
                const arr = toArr(
                  uci.get(self.config, parentSec, 'balancer_refs'),
                );
                if (!arr.includes(balId)) {
                  uci.set(self.config, parentSec, 'balancer_refs', [
                    ...arr,
                    balId,
                  ]);
                }
              }
            });
          }

          {
            const existingBalancers =
              uci.sections(self.config, 'balancer') || [];
            (uci.sections(self.config, 'priority_group') || []).forEach(
              (pg, idx) => {
                if (!pg) return;
                const parentSec = pg.section;
                const pgName = pg.name || pg['.name'] || `priority_${idx + 1}`;
                if (!parentSec) return;
                const sanitizeUci = (val) =>
                  String(val || '')
                    .replace(/[^A-Za-z0-9_]/g, '_')
                    .replace(/_+/g, '_')
                    .replace(/^_+|_+$/g, '');
                const safeParent = sanitizeUci(parentSec) || 'sec';
                const safeSuffix =
                  sanitizeUci(pgName) ||
                  sanitizeUci(pg['.name']) ||
                  `${idx + 1}`;
                const balId = `bal_${safeParent}_${safeSuffix}`;
                const balFound = existingBalancers.find(
                  (b) =>
                    b &&
                    (b['.name'] === balId ||
                      (b.name === pgName &&
                        String(b.balancer_type || 'urltest').toLowerCase() ===
                          'priority' &&
                        toArr(
                          uci.get(self.config, parentSec, 'balancer_refs'),
                        ).includes(b['.name']))),
                );
                if (
                  !alreadyMigrated &&
                  !balFound &&
                  !uci.get(self.config, balId)
                ) {
                  uci.add(self.config, 'balancer', balId);
                  uci.set(self.config, balId, 'enabled', '1');
                  uci.set(self.config, balId, 'balancer_type', 'priority');
                  uci.set(self.config, balId, 'name', pgName);
                  [
                    'health_url',
                    'active_check_interval',
                    'check_timeout',
                    'recovery_check_interval',
                    'pick_fastest',
                    'switch_to_faster_same_priority',
                    'fastest_check_interval',
                    'interrupt_exist_connections',
                    'pin_dashboard',
                  ].forEach((k) => {
                    if (pg[k] !== undefined && pg[k] !== null && pg[k] !== '') {
                      uci.set(self.config, balId, k, pg[k]);
                    }
                  });
                  const arr = toArr(
                    uci.get(self.config, parentSec, 'balancer_refs'),
                  );
                  if (!arr.includes(balId)) {
                    uci.set(self.config, parentSec, 'balancer_refs', [
                      ...arr,
                      balId,
                    ]);
                  }
                }
                const activeBalId = balFound ? balFound['.name'] : balId;
                if (!uci.get(self.config, activeBalId)) return;
                const curSecLevels = toArr(
                  uci.get(self.config, parentSec, 'outbound_group_levels'),
                );
                const curBalLevels = toArr(
                  uci.get(self.config, activeBalId, 'outbound_group_levels'),
                );
                if (
                  alreadyMigrated &&
                  (curSecLevels.length > 0 || curBalLevels.length > 0)
                )
                  return;

                const pgId = pg['.name'];
                const matchedLevels = (
                  uci.sections(self.config, 'priority_level') || []
                ).filter(
                  (pl) =>
                    pl &&
                    (pl.group === pgId ||
                      (!pl.group && pl.section === parentSec)),
                );
                if (matchedLevels.length) {
                  matchedLevels.sort((a, b) => {
                    const oa = parseInt(a.order || '0', 10);
                    const ob = parseInt(b.order || '0', 10);
                    return oa - ob;
                  });
                  const balLevels = [
                    ...(curSecLevels.length ? curSecLevels : curBalLevels),
                  ];
                  const secSources = toArr(
                    uci.get(self.config, parentSec, 'outbound_source_refs'),
                  );
                  matchedLevels.forEach((pl, lIdx) => {
                    if (String(pl.direct || '0') === '1') {
                      if (!balLevels.includes('direct'))
                        balLevels.push('direct');
                      return;
                    }
                    const plName = pl.name || `Level ${lIdx + 1}`;
                    const plId = String(pl['.name'] || '');
                    let grpSlug = sanitizeUci(plName);
                    if (!grpSlug) {
                      const idSlug = plId.startsWith('cfg')
                        ? ''
                        : sanitizeUci(plId);
                      grpSlug = idSlug || `lvl_${lIdx + 1}`;
                    }
                    const baseGrpId = `grp_${safeParent}_${grpSlug}`;
                    let targetGrpId = baseGrpId;
                    let sfx = 1;
                    while (uci.get(self.config, targetGrpId)) {
                      if (
                        uci.get(self.config, targetGrpId, 'name') === plName
                      ) {
                        break;
                      }
                      sfx++;
                      targetGrpId = `${baseGrpId}_${sfx}`;
                    }
                    if (!uci.get(self.config, targetGrpId)) {
                      uci.add(self.config, 'outbound_group', targetGrpId);
                      uci.set(self.config, targetGrpId, 'enabled', '1');
                      uci.set(self.config, targetGrpId, 'name', plName);
                      uci.set(
                        self.config,
                        targetGrpId,
                        'filter_mode',
                        pl.filter_mode || 'include',
                      );
                      uci.set(
                        self.config,
                        targetGrpId,
                        'detect_server_country',
                        pl.detect_server_country || 'flag_emoji',
                      );
                      if (secSources.length) {
                        uci.set(
                          self.config,
                          targetGrpId,
                          'source_refs',
                          secSources,
                        );
                      }
                      [
                        'include_prefixes',
                        'exclude_prefixes',
                        'include_countries',
                        'exclude_countries',
                        'include_outbounds',
                        'exclude_outbounds',
                        'include_regex',
                        'exclude_regex',
                        'include_protocols',
                        'exclude_protocols',
                        'include_transports',
                        'exclude_transports',
                        'include_securities',
                        'exclude_securities',
                        'include_ports',
                        'exclude_ports',
                      ].forEach((lk) => {
                        const vals = toArr(pl[lk]);
                        if (vals.length)
                          uci.set(self.config, targetGrpId, lk, vals);
                      });
                      const legCountries = toArr(pl.country);
                      if (
                        legCountries.length &&
                        !toArr(
                          uci.get(
                            self.config,
                            targetGrpId,
                            'include_countries',
                          ),
                        ).length
                      ) {
                        uci.set(
                          self.config,
                          targetGrpId,
                          'include_countries',
                          legCountries,
                        );
                      }
                      const legServers = toArr(pl.server_name);
                      if (
                        legServers.length &&
                        !toArr(
                          uci.get(
                            self.config,
                            targetGrpId,
                            'include_outbounds',
                          ),
                        ).length
                      ) {
                        uci.set(
                          self.config,
                          targetGrpId,
                          'include_outbounds',
                          legServers,
                        );
                      }
                      const legRegex = toArr(pl.regex);
                      if (
                        legRegex.length &&
                        !toArr(
                          uci.get(self.config, targetGrpId, 'include_regex'),
                        ).length
                      ) {
                        uci.set(
                          self.config,
                          targetGrpId,
                          'include_regex',
                          legRegex,
                        );
                      }
                      [
                        'include_proxy_parameters',
                        'exclude_proxy_parameters',
                      ].forEach((pk) => {
                        if (
                          pl[pk] !== undefined &&
                          pl[pk] !== null &&
                          pl[pk] !== ''
                        ) {
                          uci.set(self.config, targetGrpId, pk, pl[pk]);
                        }
                      });
                    }
                    if (!balLevels.includes(targetGrpId))
                      balLevels.push(targetGrpId);
                    const secGroups = toArr(
                      uci.get(self.config, parentSec, 'outbound_group_refs'),
                    );
                    if (!secGroups.includes(targetGrpId)) {
                      uci.set(self.config, parentSec, 'outbound_group_refs', [
                        ...secGroups,
                        targetGrpId,
                      ]);
                    }
                  });
                  if (balLevels.length) {
                    uci.set(
                      self.config,
                      parentSec,
                      'outbound_group_levels',
                      balLevels,
                    );
                  }
                }
              },
            );
          }

          // Prune dangling references across sections, balancers, outbound_groups, and conditions
          const validSources = new Set(
            (uci.sections(self.config, 'outbound_source') || [])
              .map((s) => (s ? s['.name'] : null))
              .filter(Boolean),
          );
          const validGroups = new Set(
            (uci.sections(self.config, 'outbound_group') || [])
              .map((g) => (g ? g['.name'] : null))
              .filter(Boolean),
          );
          const validBalancers = new Set(
            (uci.sections(self.config, 'balancer') || [])
              .map((b) => (b ? b['.name'] : null))
              .filter(Boolean),
          );
          // Deduplicate cloned atomic conditions (no writes when zero duplicates exist)
          const rawCondSections = (
            uci.sections(self.config, 'condition') || []
          ).filter((c) => c && c['.name']);
          if (rawCondSections.length > 1) {
            const condMetaKeys = new Set([
              'name',
              'condition_type',
              'type',
              'enabled',
            ]);
            const normalizeCondVal = (
              val: unknown,
            ): string | string[] | null => {
              if (Array.isArray(val)) {
                const items = val
                  .map((v) => String(v ?? '').trim())
                  .filter(Boolean);
                return items.length ? items : null;
              }
              if (val === undefined || val === null) return null;
              const s = String(val).trim();
              return s ? s : null;
            };
            const condSignature = (
              c: Record<string, unknown>,
            ): string | null => {
              const ctype = String(
                c.condition_type || c.type || 'atomic',
              ).toLowerCase();
              if (ctype === 'composite') return null;
              if (
                normalizeCondVal(c.expression) ||
                normalizeCondVal(c.members) ||
                normalizeCondVal(c.conditions)
              ) {
                return null;
              }
              const entries: Array<[string, string | string[]]> = [];
              for (const k of Object.keys(c).sort()) {
                if (k.startsWith('.') || condMetaKeys.has(k)) continue;
                const nv = normalizeCondVal(c[k]);
                if (nv !== null) entries.push([k, nv]);
              }
              if (!entries.length) return null;
              const enabledNorm = String(c.enabled ?? '1').trim() || '1';
              return JSON.stringify([enabledNorm, entries]);
            };

            const condInfos = rawCondSections
              .map((c) => ({
                id: String(c['.name']),
                name: String(c.name || '').trim(),
                sig: condSignature(c),
              }))
              .filter((info) => info.sig !== null);

            const cloneRe = /^(cond_.+?)(?:_copy\d*|_[2-9]\d*)$/;
            const condReplaceMap: Record<string, string> = {};

            // Pass 1: exact rule-identical suffixed clones (`_copy*` / `_2+`)
            const suffixGroups = new Map<string, typeof condInfos>();
            for (const info of condInfos) {
              const m = info.id.match(cloneRe);
              const baseId = m ? m[1] : info.id;
              const key = `${baseId}\0${info.sig}`;
              const grp = suffixGroups.get(key) || [];
              grp.push(info);
              suffixGroups.set(key, grp);
            }
            for (const grp of suffixGroups.values()) {
              if (grp.length < 2) continue;
              const canonical =
                grp.find((x) => !cloneRe.test(x.id)) ||
                grp.slice().sort((a, b) => a.id.length - b.id.length)[0];
              for (const item of grp) {
                if (item.id !== canonical.id) {
                  condReplaceMap[item.id] = canonical.id;
                }
              }
            }

            // Pass 2: duplicate `" Rules"` conditions with identical rules
            const rulesNameGroups = new Map<string, typeof condInfos>();
            for (const info of condInfos) {
              if (condReplaceMap[info.id]) continue;
              if (!info.name.endsWith(' Rules')) continue;
              const normName = info.name.replace(/(?:\s+Rules)+$/, ' Rules');
              const key = `${normName}\0${info.sig}`;
              const grp = rulesNameGroups.get(key) || [];
              grp.push(info);
              rulesNameGroups.set(key, grp);
            }
            for (const grp of rulesNameGroups.values()) {
              if (grp.length < 2) continue;
              const canonical =
                grp.find(
                  (x) =>
                    !cloneRe.test(x.id) && !x.name.endsWith(' Rules Rules'),
                ) ||
                grp.find((x) => !cloneRe.test(x.id)) ||
                grp.slice().sort((a, b) => a.id.length - b.id.length)[0];
              for (const item of grp) {
                if (item.id !== canonical.id) {
                  condReplaceMap[item.id] = canonical.id;
                }
              }
            }

            const dupIds = Object.keys(condReplaceMap);
            if (dupIds.length > 0) {
              for (const k of dupIds) {
                let target = condReplaceMap[k];
                const seen = new Set([k]);
                while (
                  condReplaceMap[target] &&
                  !seen.has(condReplaceMap[target])
                ) {
                  seen.add(target);
                  target = condReplaceMap[target];
                }
                condReplaceMap[k] = target;
              }
              const resolveCondId = (id: string) => condReplaceMap[id] || id;
              const asStrArr = (raw: unknown): string[] =>
                Array.isArray(raw)
                  ? raw.map((x) => String(x || '').trim()).filter(Boolean)
                  : raw
                    ? String(raw)
                        .trim()
                        .split(/[\s,]+/)
                        .filter(Boolean)
                    : [];
              const remapRefArray = (
                raw: unknown,
              ): { changed: boolean; next: string[] } => {
                const orig = asStrArr(raw);
                if (!orig.length) return { changed: false, next: orig };
                const next: string[] = [];
                const seen = new Set<string>();
                let changed = false;
                for (const item of orig) {
                  const m = item.match(/^([+!-])(.*)$/);
                  const prefix = m ? m[1] : '';
                  const core = m ? m[2] : item;
                  const mapped = resolveCondId(core);
                  if (mapped !== core) changed = true;
                  const token = `${prefix}${mapped}`;
                  if (seen.has(token)) {
                    changed = true;
                  } else {
                    seen.add(token);
                    next.push(token);
                  }
                }
                return { changed, next };
              };
              const dupPattern = new RegExp(
                `(^|[^A-Za-z0-9_])(${dupIds
                  .map((d) => d.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'))
                  .join('|')})(?=$|[^A-Za-z0-9_])`,
                'g',
              );
              const remapExpr = (
                raw: unknown,
              ): { changed: boolean; next: string } => {
                const s = String(raw ?? '');
                if (!s) return { changed: false, next: '' };
                const next = s.replace(dupPattern, (_m, lead, id) => {
                  return `${lead}${resolveCondId(id)}`;
                });
                return { changed: next !== s, next };
              };

              for (const sec of uci.sections(self.config, 'section') || []) {
                if (!sec || !sec['.name']) continue;
                const sid = String(sec['.name']);
                const refsRes = remapRefArray(
                  uci.get(self.config, sid, 'condition_refs'),
                );
                if (refsRes.changed) {
                  uci.set(self.config, sid, 'condition_refs', refsRes.next);
                }
                const exprRes = remapExpr(
                  uci.get(self.config, sid, 'condition_expression'),
                );
                if (exprRes.changed) {
                  uci.set(
                    self.config,
                    sid,
                    'condition_expression',
                    exprRes.next,
                  );
                }
                const implicitDupTarget = condReplaceMap[`cond_${sid}`];
                if (
                  implicitDupTarget &&
                  !asStrArr(uci.get(self.config, sid, 'condition_refs'))
                    .length &&
                  !String(
                    uci.get(self.config, sid, 'condition_expression') || '',
                  ).trim()
                ) {
                  uci.set(self.config, sid, 'condition_refs', [
                    implicitDupTarget,
                  ]);
                }
              }

              for (const c of rawCondSections) {
                const cid = String(c['.name']);
                if (condReplaceMap[cid]) continue;
                for (const listKey of ['members', 'conditions']) {
                  const res = remapRefArray(uci.get(self.config, cid, listKey));
                  if (res.changed) {
                    uci.set(self.config, cid, listKey, res.next);
                  }
                }
                const exprRes = remapExpr(
                  uci.get(self.config, cid, 'expression'),
                );
                if (exprRes.changed) {
                  uci.set(self.config, cid, 'expression', exprRes.next);
                }
              }

              for (const dupId of dupIds) {
                uci.remove(self.config, dupId);
              }
            }
          }

          const validConditions = new Set(
            (uci.sections(self.config, 'condition') || [])
              .map((c) => (c ? c['.name'] : null))
              .filter(Boolean),
          );

          const pruneList = (sid, key, validSet, allowPrefix, allowDirect) => {
            const raw = uci.get(self.config, sid, key);
            const cur = allowDirect
              ? Array.isArray(raw)
                ? raw.map((x) => String(x).trim()).filter(Boolean)
                : raw
                  ? String(raw).trim().startsWith('srv:')
                    ? [String(raw).trim()]
                    : toArr(raw)
                  : []
              : toArr(raw);
            if (!cur.length) return;
            const next = cur.filter((tok) => {
              if (
                allowDirect &&
                (tok === 'direct' || String(tok).startsWith('srv:'))
              )
                return true;
              const bare = allowPrefix ? stripPrefix(tok) : tok;
              return validSet.has(bare);
            });
            if (next.length !== cur.length) {
              if (next.length) uci.set(self.config, sid, key, next);
              else uci.unset(self.config, sid, key);
            }
          };

          const validGroupsAndSources = new Set([
            ...validGroups,
            ...validSources,
            ...validBalancers,
          ]);
          const hasModularEntitiesMigration = appliedMigrations.includes(
            'modular_entities_v1',
          );
          (uci.sections(self.config, 'outbound_source') || []).forEach(
            (src) => {
              const sid = src ? src['.name'] : null;
              if (!sid) return;
              const explicitSt = String(src.source_type || '')
                .trim()
                .toLowerCase();
              if (!explicitSt) return;
              if (explicitSt !== 'subscription') {
                uci.unset(self.config, sid, 'url');
              }
              if (explicitSt !== 'proxy_links' && explicitSt !== 'links') {
                uci.unset(self.config, sid, 'proxy_links');
                uci.unset(self.config, sid, 'proxy_links_text');
                uci.unset(self.config, sid, 'selector_proxy_links');
                uci.unset(self.config, sid, 'selector_proxy_links_text');
              }
              if (explicitSt !== 'amnezia_config' && explicitSt !== 'awg') {
                uci.unset(self.config, sid, 'amnezia_configs');
                uci.unset(self.config, sid, 'selector_amnezia_configs');
                uci.unset(self.config, sid, 'amnezia_conf_text');
              }
              if (explicitSt !== 'outbound_json' && explicitSt !== 'json') {
                uci.unset(self.config, sid, 'outbound_jsons');
                uci.unset(self.config, sid, 'outbound_json');
              }
              if (explicitSt !== 'fptn') {
                uci.unset(self.config, sid, 'access_token');
              }
            },
          );
          (uci.sections(self.config, 'section') || []).forEach((sec) => {
            const sid = sec ? sec['.name'] : null;
            if (!sid) return;
            pruneList(sid, 'condition_refs', validConditions, true, false);
            pruneList(sid, 'outbound_source_refs', validSources, false, false);
            pruneList(sid, 'outbound_group_refs', validGroups, false, false);
            pruneList(sid, 'balancer_refs', validBalancers, false, false);
            pruneList(
              sid,
              'outbound_group_levels',
              validGroupsAndSources,
              false,
              true,
            );
            if (hasModularEntitiesMigration) {
              const safeSid = String(sid).replace(/[^A-Za-z0-9_]/g, '_');
              const remainingRefs = toArr(
                uci.get(self.config, sid, 'outbound_source_refs'),
              );
              if (!remainingRefs.includes(`src_json_${safeSid}`)) {
                uci.unset(self.config, sid, 'outbound_jsons');
                uci.unset(self.config, sid, 'outbound_json');
              }
              if (!remainingRefs.includes(`src_links_${safeSid}`)) {
                uci.unset(self.config, sid, 'selector_proxy_links');
                uci.unset(self.config, sid, 'selector_proxy_links_text');
                uci.unset(self.config, sid, 'proxy_links');
                uci.unset(self.config, sid, 'proxy_links_text');
              }
              if (
                !remainingRefs.includes(`src_amnezia_${safeSid}`) &&
                !remainingRefs.includes(`src_awg_${safeSid}`)
              ) {
                uci.unset(self.config, sid, 'selector_amnezia_configs');
                uci.unset(self.config, sid, 'amnezia_configs');
                uci.unset(self.config, sid, 'amnezia_conf_text');
              }
            }
          });
          (uci.sections(self.config, 'balancer') || []).forEach((bal) => {
            const bid = bal ? bal['.name'] : null;
            if (!bid) return;
            if (uci.get(self.config, bid, 'source_refs') != null) {
              uci.unset(self.config, bid, 'source_refs');
            }
            if (uci.get(self.config, bid, 'group_refs') != null) {
              uci.unset(self.config, bid, 'group_refs');
            }
            pruneList(
              bid,
              'outbound_group_levels',
              validGroupsAndSources,
              false,
              true,
            );
          });
          (uci.sections(self.config, 'outbound_group') || []).forEach((grp) => {
            const gid = grp ? grp['.name'] : null;
            if (!gid) return;
            pruneList(gid, 'source_refs', validSources, false, false);
            pruneList(gid, 'outbound_sources', validSources, false, false);
          });
          (uci.sections(self.config, 'condition') || []).forEach((cond) => {
            const cid = cond ? cond['.name'] : null;
            if (!cid) return;
            pruneList(cid, 'members', validConditions, true, false);
          });
          const validSectionIds = new Set(
            (uci.sections(self.config, 'section') || [])
              .map((s) => (s ? s['.name'] : null))
              .filter(Boolean),
          );
          const sourceByName = new Map(
            (uci.sections(self.config, 'outbound_source') || [])
              .filter((s) => s && s['.name'])
              .map((s) => [s['.name'], s]),
          );
          const toStrList = (raw) => {
            if (Array.isArray(raw))
              return raw.map((x) => String(x || '').trim()).filter(Boolean);
            if (raw == null) return [];
            return String(raw)
              .split(/[\s,]+/)
              .map((x) => x.trim())
              .filter(Boolean);
          };
          const getSourceUrls = (src) => {
            if (!src) return [];
            return [
              ...toStrList(src.url),
              ...toStrList(src.subscription_urls),
            ].filter(Boolean);
          };
          const allSourceUrls = new Set(
            Array.from(sourceByName.values()).flatMap((s) => getSourceUrls(s)),
          );
          [
            'urltest',
            'priority_group',
            'priority_level',
            'subscription_url',
            'section_interface',
          ].forEach((childType) => {
            (uci.sections(self.config, childType) || []).forEach((child) => {
              if (!child) return;
              const cid = child['.name'];
              const parentSec = String(child.section || '').trim();
              if (cid && parentSec && !validSectionIds.has(parentSec)) {
                uci.remove(self.config, cid);
                return;
              }
              if (
                childType === 'subscription_url' &&
                cid &&
                parentSec &&
                sourceByName.size > 0
              ) {
                const childUrl = String(child.url || '').trim();
                const secRefs = toStrList(
                  uci.get(self.config, parentSec, 'outbound_source_refs'),
                );
                const attachedUrls = new Set(
                  secRefs.flatMap((id) => getSourceUrls(sourceByName.get(id))),
                );
                const hasNonDpiRef = secRefs.some((id) => {
                  const st = String(
                    sourceByName.get(id)?.source_type || 'subscription',
                  ).toLowerCase();
                  return st !== 'desync';
                });
                if (
                  childUrl &&
                  !attachedUrls.has(childUrl) &&
                  (allSourceUrls.has(childUrl) || hasNonDpiRef)
                ) {
                  uci.remove(self.config, cid);
                }
              }
            });
          });
        } catch (_e) {}
        return form.Map.prototype.load.call(self);
      });
    };
    tachyonMap.handleSaveApply = EntryPoint.handleSaveApply;

    const rawTabOrder = uci.get(UCI_PACKAGE, 'settings', 'tab_order');
    const savedOrder = Array.isArray(rawTabOrder)
      ? rawTabOrder
      : typeof rawTabOrder === 'string' && rawTabOrder.trim()
        ? rawTabOrder.trim().split(/\s+/)
        : [];

    const defaultTabOrder = [
      'dashboard',
      'section',
      'server',
      'profile',
      'schedule',
      'guest_mode',
      'monitoring',
      'diagnostic',
      'updates',
      'settings',
      'telegram',
    ];

    const tabOrder = ['dashboard'];
    savedOrder.forEach((id) => {
      if (defaultTabOrder.indexOf(id) >= 0 && tabOrder.indexOf(id) < 0) {
        tabOrder.push(id);
      }
    });
    defaultTabOrder.forEach((id) => {
      if (tabOrder.indexOf(id) < 0) {
        tabOrder.push(id);
      }
    });

    const configuredDefaultTab = uci.get(
      UCI_PACKAGE,
      'settings',
      'default_tab',
    );
    const defaultTab =
      configuredDefaultTab && configuredDefaultTab !== 'settings'
        ? configuredDefaultTab
        : 'dashboard';

    const isTabVisible = (id) => {
      if (
        typeof main.isTabAllowedInEdition === 'function' &&
        !main.isTabAllowedInEdition(id, uiCapabilities.edition)
      ) {
        return false;
      }
      if (typeof main.isTabVisibleInUci === 'function') {
        return main.isTabVisibleInUci(id, function (opt) {
          return uci.get(UCI_PACKAGE, 'settings', opt);
        });
      }
      return uci.get(UCI_PACKAGE, 'settings', 'show_tab_' + id) !== '0';
    };

    let activeSectionSubTab = (() => {
      if (typeof main.getSavedActiveNavKey === 'function') {
        const saved = main.getSavedActiveNavKey();
        if (saved && saved.startsWith('section:')) {
          const sub = saved.slice('section:'.length);
          if (
            ['sections', 'conditions', 'outbounds', 'balancers'].includes(sub)
          ) {
            return sub;
          }
        }
      }
      return 'sections';
    })();
    let selectSectionSubTabFn = null;
    const gridSectionRegistry = {};

    const subTabToEntityType = {
      sections: 'section',
      section: 'section',
      conditions: 'condition',
      condition: 'condition',
      outbounds: 'outbound_source',
      outbound_source: 'outbound_source',
      balancers: 'balancer',
      balancer: 'balancer',
      server: 'server',
      profile: 'profile',
      schedule: 'schedule',
    };

    const entityTypeToSubTab = {
      section: 'sections',
      condition: 'conditions',
      outbound_source: 'outbounds',
      balancer: 'balancers',
    };

    const openEntityModalDirect = (entityType, targetSid, subTab) => {
      const resolvedSubTab =
        subTab || entityTypeToSubTab[entityType] || activeSectionSubTab;
      const resolvedType =
        subTabToEntityType[entityType] ||
        subTabToEntityType[resolvedSubTab] ||
        entityType;

      try {
        if (typeof ui !== 'undefined' && typeof ui.hideModal === 'function') {
          ui.hideModal();
        }
      } catch (_e) {
        // ignore
      }

      const directRef = targetSid ? gridSectionRegistry[resolvedType] : null;
      if (directRef && typeof directRef.renderMoreOptionsModal === 'function') {
        const triggerDirect = () => {
          try {
            if (typeof document !== 'undefined') {
              const cardEl = document.querySelector(
                `.tachyon-studio-card[data-sid="${targetSid}"]`,
              );
              if (
                cardEl &&
                (cardEl as any).offsetParent !== null &&
                typeof cardEl.scrollIntoView === 'function'
              ) {
                cardEl.scrollIntoView({ behavior: 'smooth', block: 'center' });
              }
            }
            directRef.renderMoreOptionsModal(targetSid);
          } catch (_err) {
            // ignore
          }
        };
        if (
          typeof window !== 'undefined' &&
          typeof window.setTimeout === 'function'
        ) {
          window.setTimeout(triggerDirect, 30);
        } else {
          triggerDirect();
        }
        return;
      }

      if (
        ['sections', 'conditions', 'outbounds', 'balancers'].includes(
          resolvedSubTab,
        )
      ) {
        activeSectionSubTab = resolvedSubTab;
        const switchedByShell =
          typeof main.activateAppShellNavKey === 'function' &&
          main.activateAppShellNavKey(`section:${resolvedSubTab}`);
        if (!switchedByShell) {
          const navSub =
            typeof document !== 'undefined'
              ? document.querySelector(
                  `.tachyon-sidebar__subitem[data-nav-key="section:${resolvedSubTab}"]`,
                )
              : null;
          if (navSub && typeof navSub.click === 'function') {
            navSub.click();
          } else {
            const topTab =
              typeof document !== 'undefined'
                ? document.querySelector(
                    '.cbi-tabmenu > li[data-tab="cbi-tachyon-section"] a, .cbi-tabmenu > li[data-tab="section"] a',
                  )
                : null;
            if (topTab && typeof topTab.click === 'function') {
              topTab.click();
            }
            if (typeof selectSectionSubTabFn === 'function') {
              selectSectionSubTabFn(resolvedSubTab);
            }
          }
        }
      }

      if (!targetSid) return;

      const triggerOpen = () => {
        try {
          if (typeof document !== 'undefined') {
            const cardEl = document.querySelector(
              `.tachyon-studio-card[data-sid="${targetSid}"]`,
            );
            if (
              cardEl &&
              (cardEl as any).offsetParent !== null &&
              typeof cardEl.scrollIntoView === 'function'
            ) {
              cardEl.scrollIntoView({ behavior: 'smooth', block: 'center' });
            }
          }
          const ref = gridSectionRegistry[resolvedType];
          if (ref && typeof ref.renderMoreOptionsModal === 'function') {
            ref.renderMoreOptionsModal(targetSid);
          }
        } catch (_err) {
          // ignore
        }
      };

      if (
        typeof window !== 'undefined' &&
        typeof window.setTimeout === 'function'
      ) {
        window.setTimeout(triggerOpen, 30);
      } else {
        triggerOpen();
      }
    };

    if (typeof globalThis !== 'undefined') {
      globalThis.__tachyonOpenEntityModal = openEntityModalDirect;
    }

    const selectSectionSubTabExternal = (targetKey, targetSid) => {
      activeSectionSubTab = targetKey;
      if (targetSid) {
        const entityType = subTabToEntityType[targetKey] || targetKey;
        openEntityModalDirect(entityType, targetSid, targetKey);
        return;
      }
      if (typeof selectSectionSubTabFn === 'function') {
        selectSectionSubTabFn(targetKey);
      }
    };

    const mountAllStudioDecks = (mapEl) => {
      if (typeof main.mountTachyonStudioDeck !== 'function') return;
      const root = mapEl || document;
      const targets = [
        {
          type: 'section',
          el:
            root.querySelector(
              '#cbi-tachyon-section .tachyon-section-subpane[data-subtab="sections"]',
            ) || root.querySelector('#cbi-tachyon-section'),
        },
        {
          type: 'condition',
          el: root.querySelector('#cbi-tachyon-condition'),
        },
        {
          type: 'outbound_source',
          el: root.querySelector('#cbi-tachyon-outbound_source'),
        },
        {
          type: 'balancer',
          el: root.querySelector('#cbi-tachyon-balancer'),
        },
        {
          type: 'server',
          el: root.querySelector('#cbi-tachyon-server'),
        },
        {
          type: 'profile',
          el: root.querySelector('#cbi-tachyon-profile'),
        },
        {
          type: 'schedule',
          el: root.querySelector('#cbi-tachyon-schedule'),
        },
      ];
      const isTestEnv = Boolean(
        typeof globalThis !== 'undefined' &&
          ((globalThis as any).__vitest_worker__ ||
            (typeof process !== 'undefined' && process.env?.VITEST)),
      );
      targets.forEach(({ type, el }) => {
        const ref = gridSectionRegistry[type];
        if (!ref || !el) return;
        el.classList.add('tachyon-studio-managed');
        let mountedOnce = false;
        let visibilityObserver = null;
        const disconnectObserver = () => {
          if (visibilityObserver) {
            try {
              visibilityObserver.disconnect();
            } catch (_e) {}
            visibilityObserver = null;
          }
        };
        const doMount = () => {
          mountedOnce = true;
          disconnectObserver();
          main.mountTachyonStudioDeck({
            type,
            sectionRef: ref,
            containerEl: el,
            onShowSectionRules: (sid) =>
              section && typeof section.showSectionRulesModal === 'function'
                ? section.showSectionRulesModal(sid)
                : null,
            onCloneSection: (sid) =>
              section && typeof section.cloneSection === 'function'
                ? section.cloneSection(sid)
                : null,
            onNavigateSubTab: selectSectionSubTabExternal,
          });
        };
        const ensureMounted = () => {
          if (!mountedOnce) doMount();
        };
        ref._refreshStudioDeck = doMount;
        ref._ensureStudioDeckMounted = ensureMounted;
        const tabPane = el.closest
          ? el.closest('.cbi-tab, .cbi-tab-descr, .cbi-tab-disabled')
          : null;
        const subPane = el.closest
          ? el.closest('.tachyon-section-subpane')
          : null;
        const isCurrentlyHidden = () => {
          if (isTestEnv) return false;
          if (tabPane) {
            if (
              tabPane.classList &&
              (tabPane.classList.contains('cbi-tab-descr') ||
                tabPane.classList.contains('cbi-tab-disabled'))
            ) {
              return true;
            }
            if (tabPane.style && tabPane.style.display === 'none') {
              return true;
            }
          }
          if (subPane) {
            const subTabKey = subPane.getAttribute
              ? subPane.getAttribute('data-subtab')
              : null;
            if (subTabKey && subTabKey !== activeSectionSubTab) {
              return true;
            }
            if (subPane.style && subPane.style.display === 'none') {
              return true;
            }
          }
          return false;
        };
        if (isCurrentlyHidden()) {
          if (typeof MutationObserver === 'function') {
            visibilityObserver = new MutationObserver(() => {
              if (!mountedOnce && !isCurrentlyHidden()) {
                ensureMounted();
              }
            });
            if (tabPane) {
              visibilityObserver.observe(tabPane, {
                attributes: true,
                attributeFilter: ['class', 'style'],
              });
            }
            if (subPane && subPane !== tabPane) {
              visibilityObserver.observe(subPane, {
                attributes: true,
                attributeFilter: ['class', 'style'],
              });
            }
          }
        } else {
          doMount();
        }
      });
    };

    const mountShellOnMap = (mapEl) => {
      if (typeof main.mountTachyonAppShell === 'function') {
        main.mountTachyonAppShell({
          mapEl: mapEl || document.getElementById('cbi-tachyon'),
          defaultNavKey: defaultTab,
          uiCapabilities,
          onSelectSectionSubTab: selectSectionSubTabExternal,
          getActiveSectionSubTab: () => activeSectionSubTab,
          isTabVisible,
          getTabOrder: () => {
            const raw = uci.get(UCI_PACKAGE, 'settings', 'tab_order');
            if (Array.isArray(raw)) return raw;
            if (typeof raw === 'string' && raw.trim()) {
              return raw.trim().split(/\s+/);
            }
            return tabOrder;
          },
          onReloadMap: () =>
            Promise.resolve(
              typeof tachyonMap.reset === 'function'
                ? tachyonMap.reset()
                : tachyonMap
                    .load()
                    .then(() =>
                      typeof tachyonMap.renderContents === 'function'
                        ? tachyonMap.renderContents()
                        : tachyonMap.render(),
                    ),
            ).catch(() => null),
        });
      }
    };

    const mountSectionSubTabs = (mapEl) => {
      const root = mapEl || document;
      const secEl = root.querySelector('#cbi-tachyon-section');
      if (!secEl) return;

      const condEl = root.querySelector('#cbi-tachyon-condition');
      const outEl = root.querySelector('#cbi-tachyon-outbound_source');
      const balEl = root.querySelector('#cbi-tachyon-balancer');

      // Remove top-level tab entries for sub-sections so only "Sections" stays in the main navbar
      const stripTopTabs = (scope) => {
        [
          'condition',
          'cbi-tachyon-condition',
          'outbound_source',
          'cbi-tachyon-outbound_source',
          'balancer',
          'cbi-tachyon-balancer',
        ].forEach((tabId) => {
          (scope || document)
            .querySelectorAll(
              `.cbi-tabmenu > li[data-tab="${tabId}"], .cbi-tabmenu > [data-tab="${tabId}"]`,
            )
            .forEach((li) => {
              if (!li.closest('.tachyon-section-subtabs')) {
                li.remove();
              }
            });
        });
      };
      stripTopTabs(root);
      if (typeof window !== 'undefined') {
        window.requestAnimationFrame(() => stripTopTabs(document));
        window.setTimeout(() => stripTopTabs(document), 120);
      }

      if (secEl.querySelector('.tachyon-section-subtabs')) {
        return;
      }

      const subTabsDef = [
        { key: 'sections', label: _('Sections'), visId: 'section' },
        { key: 'conditions', label: _('Conditions'), visId: 'conditions' },
        { key: 'outbounds', label: _('Outbounds'), visId: 'outbounds' },
        { key: 'balancers', label: _('Balancers'), visId: 'balancers' },
      ];

      const paneSections = E(
        'div',
        {
          class: 'tachyon-section-subpane',
          'data-subtab': 'sections',
          style: 'max-width: 100%;',
        },
        [],
      );
      while (secEl.firstChild) {
        paneSections.appendChild(secEl.firstChild);
      }

      const wrapAuxSection = (key, el) => {
        const pane = E(
          'div',
          {
            class: 'tachyon-section-subpane',
            'data-subtab': key,
            style: 'display: none; max-width: 100%;',
          },
          [],
        );
        if (el) {
          el.removeAttribute('data-tab');
          el.removeAttribute('data-tab-title');
          el.removeAttribute('data-tab-active');
          el.classList.remove('cbi-tab-disabled');
          el.style.display = '';
          pane.appendChild(el);
        }
        return pane;
      };

      const paneConditions = wrapAuxSection('conditions', condEl);
      const paneOutbounds = wrapAuxSection('outbounds', outEl);
      const paneBalancers = wrapAuxSection('balancers', balEl);

      const panesByKey = {
        sections: paneSections,
        conditions: paneConditions,
        outbounds: paneOutbounds,
        balancers: paneBalancers,
      };

      const tabItems = {};
      const selectSubTab = (targetKey, persistNav = false) => {
        activeSectionSubTab = targetKey;
        if (persistNav && typeof main.setActiveShellNavKey === 'function') {
          main.setActiveShellNavKey(`section:${targetKey}`);
        }
        subTabsDef.forEach(({ key }) => {
          const li = tabItems[key];
          const pane = panesByKey[key];
          const isActive = key === targetKey;
          if (li) {
            li.className = isActive ? 'cbi-tab' : 'cbi-tab-disabled';
          }
          if (pane) {
            pane.style.display = isActive ? '' : 'none';
          }
        });
        const entityKey = subTabToEntityType[targetKey] || targetKey;
        const targetRef = gridSectionRegistry[entityKey];
        if (
          targetRef &&
          typeof targetRef._ensureStudioDeckMounted === 'function' &&
          !secEl.classList.contains('cbi-tab-descr') &&
          !secEl.classList.contains('cbi-tab-disabled') &&
          secEl.style.display !== 'none'
        ) {
          targetRef._ensureStudioDeckMounted();
        }
      };

      let visibleSubTabsCount = 0;
      const subTabMenu = E(
        'ul',
        {
          class: 'cbi-tabmenu tachyon-section-subtabs',
          style: 'margin: 0 0 14px 0;',
        },
        subTabsDef.map(({ key, label, visId }) => {
          const isVis = isTabVisible(visId);
          if (isVis) visibleSubTabsCount += 1;
          const li = E(
            'li',
            {
              class:
                key === activeSectionSubTab ? 'cbi-tab' : 'cbi-tab-disabled',
              'data-subtab': key,
              style: isVis ? '' : 'display: none;',
            },
            [
              E(
                'a',
                {
                  href: '#',
                  click: (ev) => {
                    ev.preventDefault();
                    ev.stopPropagation();
                    selectSubTab(key, true);
                  },
                },
                label,
              ),
            ],
          );
          tabItems[key] = li;
          return li;
        }),
      );
      if (visibleSubTabsCount <= 1) {
        subTabMenu.style.display = 'none';
      }

      secEl.appendChild(subTabMenu);
      secEl.appendChild(paneSections);
      secEl.appendChild(paneConditions);
      secEl.appendChild(paneOutbounds);
      secEl.appendChild(paneBalancers);

      selectSectionSubTabFn = selectSubTab;
      selectSubTab(activeSectionSubTab, false);
    };

    // Shell/decoration mounting is cosmetic: a throw here must not reject
    // map.render(), because LuCI then leaves the boot loader on screen and the
    // whole panel is unusable even though the form itself rendered fine.
    const mountAfterMapRender = (mapEl) => {
      const mounts = [
        ['section sub-tabs', mountSectionSubTabs],
        ['studio decks', mountAllStudioDecks],
        ['app shell', mountShellOnMap],
      ];
      for (const [label, mount] of mounts) {
        try {
          mount(mapEl);
        } catch (error) {
          console.error(`[tachyon] ${label} mount failed:`, error);
        }
      }
    };

    const origMapRender = tachyonMap.render;
    tachyonMap.render = function () {
      return origMapRender.apply(this, arguments).then((mapEl) => {
        mountAfterMapRender(mapEl);
        return mapEl;
      });
    };

    if (typeof tachyonMap.renderContents === 'function') {
      const origRenderContents = tachyonMap.renderContents;
      tachyonMap.renderContents = function () {
        if (typeof main.setShellRestoringTab === 'function') {
          main.setShellRestoringTab(true);
        }
        return origRenderContents.apply(this, arguments).then(
          (mapEl) => {
            mountAfterMapRender(mapEl);
            if (
              typeof main.mountTachyonAppShell !== 'function' &&
              typeof main.setShellRestoringTab === 'function'
            ) {
              main.setShellRestoringTab(false);
            }
            return mapEl;
          },
          (err) => {
            if (typeof main.setShellRestoringTab === 'function') {
              main.setShellRestoringTab(false);
            }
            throw err;
          },
        );
      };
    }

    // Index [data-field] once per synchronous checkDepends pass instead of one DOM query per lookup.
    const origFindElements = tachyonMap.findElements
      ? tachyonMap.findElements.bind(tachyonMap)
      : null;
    const origCheckDepends = tachyonMap.checkDepends
      ? tachyonMap.checkDepends.bind(tachyonMap)
      : null;
    let dataFieldIndex: Map<string, Element[]> | null = null;
    if (origFindElements) {
      tachyonMap.findElements = function (...args: unknown[]) {
        if (dataFieldIndex && args.length === 2 && args[0] === 'data-field') {
          return dataFieldIndex.get(String(args[1])) || [];
        }
        return origFindElements.apply(this, args);
      };
    }
    if (origCheckDepends) {
      tachyonMap.checkDepends = function (...args: unknown[]) {
        if (dataFieldIndex || !this.root) {
          return origCheckDepends.apply(this, args);
        }
        dataFieldIndex = new Map();
        for (const el of this.root.querySelectorAll('[data-field]')) {
          const key =
            (el as HTMLElement).dataset.field || el.getAttribute('data-field');
          if (!key) continue;
          const list = dataFieldIndex.get(key);
          if (list) {
            list.push(el);
          } else {
            dataFieldIndex.set(key, [el]);
          }
        }
        try {
          return origCheckDepends.apply(this, args);
        } finally {
          dataFieldIndex = null;
        }
      };
    }

    const sectionFactories = {
      dashboard: () => {
        const s = tachyonMap.section(
          form.TypedSection,
          'dashboard',
          _('Dashboard'),
        );
        s.anonymous = true;
        s.addremove = false;
        s.cfgsections = function () {
          return ['dashboard'];
        };
        dashboard.createDashboardContent(s);
        return s;
      },
      section: () => {
        const s = tachyonMap.section(
          form.GridSection,
          'section',
          _('Sections'),
          _(
            'Drag rows to change priority. The rule at the top is checked first.',
          ),
        );
        configureGridSection(s, 'section', _('Section'), _('Add a section'));
        gridSectionRegistry.section = s;
        section.configureSectionSection(s, {
          loadActionProvidersAvailability: loadUiCapabilities,
        });
        section.createSectionContent(s);

        const sCond = tachyonMap.section(
          form.GridSection,
          'condition',
          _('Conditions'),
          _(
            'Reusable atomic traffic conditions and composite boolean rules (AND / OR / NOT) with 2-mode Rule Tracer.',
          ),
        );
        configureGridSection(
          sCond,
          'condition',
          _('Condition'),
          _('Add a condition'),
        );
        gridSectionRegistry.condition = sCond;
        conditions.configureConditionsSection(sCond);
        conditions.createConditionsContent(sCond);

        const sOut = tachyonMap.section(
          form.GridSection,
          'outbound_source',
          _('Outbounds'),
          _(
            'Layer 1: Global Server Pool (subscriptions, proxy share links, network interfaces, JSON outbounds) imported once and shared across all groups and sections.',
          ),
        );
        configureGridSection(
          sOut,
          'outbound_source',
          _('Outbound Source'),
          _('Add an outbound source'),
        );
        gridSectionRegistry.outbound_source = sOut;
        outbounds.configureOutboundsSection(sOut);
        outbounds.createOutboundsContent(sOut);

        const sBal = tachyonMap.section(
          form.GridSection,
          'balancer',
          _('Balancers'),
          _(
            'Reusable URLTest and Priority selection policies decoupled from specific server pools.',
          ),
        );
        configureGridSection(
          sBal,
          'balancer',
          _('Balancer'),
          _('Add a balancer'),
        );
        gridSectionRegistry.balancer = sBal;
        if (typeof balancers.configureBalancersSection === 'function') {
          balancers.configureBalancersSection(sBal);
        }
        balancers.createBalancersContent(sBal);

        return s;
      },
      server: () => {
        if (
          typeof server === 'undefined' ||
          !hasEditionFeature('server_inbounds')
        ) {
          return null;
        }
        const s = tachyonMap.section(
          form.GridSection,
          'server',
          _('Servers'),
          _(
            'Accept external proxy connections and route them with Tachyon Core.',
          ),
        );
        configureGridSection(
          s,
          'server',
          _('Server'),
          _('Add a server inbound'),
        );
        gridSectionRegistry.server = s;
        serverSectionRef = s;
        server.configureServerSubscription(s);
        server.configureServerSection(s, {
          loadCapabilities: loadUiCapabilities,
        });
        bindServerModalLifecycle(s);
        server.createServerContent(s, uiCapabilities);
        return s;
      },
      profile: () => {
        if (typeof parental === 'undefined' || !hasEditionFeature('parental')) {
          return null;
        }
        const s = tachyonMap.section(
          form.GridSection,
          'profile',
          _('Family Profiles'),
          _(
            'Group devices into family profiles to manage content filtering, SafeSearch, and screen time limits in one place.',
          ),
        );
        configureGridSection(
          s,
          'profile',
          _('Family Profile'),
          _('Add a family profile'),
        );
        gridSectionRegistry.profile = s;
        parental.createProfileContent(s);
        return s;
      },
      schedule: () => {
        if (typeof parental === 'undefined' || !hasEditionFeature('parental')) {
          return null;
        }
        const s = tachyonMap.section(
          form.GridSection,
          'schedule',
          _('Parental Control'),
          _(
            'Block internet access or specific proxy sections for family profiles or individual devices based on time and days.',
          ),
        );
        configureGridSection(
          s,
          'schedule',
          _('Schedule Rule'),
          _('Add a schedule rule'),
        );
        gridSectionRegistry.schedule = s;
        parental.createParentalContent(s);
        return s;
      },
      guest_mode: () => {
        if (typeof parental === 'undefined' || !hasEditionFeature('parental')) {
          return null;
        }
        const s = tachyonMap.section(
          form.TypedSection,
          'guest_mode',
          _('Guest Mode'),
          _(
            'Guest mode isolates guest devices from local LAN and router administration, while allowing internet access with daily quotas and schedules.',
          ),
        );
        s.anonymous = true;
        s.addremove = false;
        s.cfgsections = function () {
          return ['guest_mode'];
        };
        parental.createGuestModeContent(s);
        return s;
      },
      monitoring: () => {
        const s = tachyonMap.section(
          form.TypedSection,
          'monitoring',
          _('Monitoring'),
        );
        s.anonymous = true;
        s.addremove = false;
        s.cfgsections = function () {
          return ['monitoring'];
        };
        monitoring.createMonitoringContent(s);
        return s;
      },
      diagnostic: () => {
        const s = tachyonMap.section(
          form.TypedSection,
          'diagnostic',
          _('Diagnostics'),
        );
        s.anonymous = true;
        s.addremove = false;
        s.cfgsections = function () {
          return ['diagnostic'];
        };
        diagnostic.createDiagnosticContent(s);
        return s;
      },
      updates: () => {
        const s = tachyonMap.section(
          form.TypedSection,
          'updates',
          _('Components'),
        );
        s.anonymous = true;
        s.addremove = false;
        s.cfgsections = function () {
          return ['updates'];
        };
        updates.createUpdatesContent(s);
        return s;
      },
      settings: () => {
        const s = tachyonMap.section(
          form.TypedSection,
          'settings',
          _('Settings'),
        );
        s.anonymous = true;
        s.addremove = false;
        s.cfgsections = function () {
          return ['settings'];
        };
        uiCapabilities.loadPlatform = loadUiCapabilities;
        settings.createSettingsContent(s, uiCapabilities);
        return s;
      },
      telegram: () => {
        if (!hasEditionFeature('tg_bot')) {
          return null;
        }
        const s = tachyonMap.section(
          form.TypedSection,
          'telegram',
          _('Telegram Bot'),
        );
        s.anonymous = true;
        s.addremove = false;
        s.cfgsections = function () {
          return ['telegram'];
        };
        settings.createTelegramContent(s);
        return s;
      },
    };

    // Instantiate all sections in configured tab order so switching between Simple and Advanced modes works reliably
    for (const tabId of tabOrder) {
      if (typeof sectionFactories[tabId] === 'function') {
        sectionFactories[tabId]();
      }
    }

    const capabilitiesTask = loadUiCapabilities().catch(() => null);
    await Promise.race([
      capabilitiesTask,
      new Promise((resolve) => window.setTimeout(resolve, 250)),
    ]);

    if (!window.location.hash || window.location.hash === '#') {
      try {
        if (
          typeof L !== 'undefined' &&
          L.session &&
          typeof L.session.setLocalData === 'function'
        ) {
          L.session.setLocalData('tab', null);
        }
      } catch (_e) {}
    }

    const rendered = await tachyonMap.render();
    if (typeof main.mountLanguageSelector === 'function') {
      window.requestAnimationFrame(() => {
        const langSlot = document.querySelector('.tachyon-topbar__lang-slot');
        main.mountLanguageSelector(uiCapabilities, langSlot || undefined);
      });
    }
    try {
      main.coreService({
        waitForLogWatcherStart: loadUiCapabilities,
        logWatcherStartDelayMs: 5000,
      });
    } catch (error) {
      // Background watchers are optional; never fail the first paint over them.
      console.error('[tachyon] core service init failed:', error);
    }

    if (
      (!window.location.hash || window.location.hash === '#') &&
      typeof main.mountTachyonAppShell !== 'function'
    ) {
      const targetTabKey = defaultTab;
      window.requestAnimationFrame(() => {
        const tabLink = document.querySelector(
          `.cbi-tab[data-tab="cbi-tachyon-${targetTabKey}"] a, ` +
            `.cbi-tab[data-tab="${targetTabKey}"] a, ` +
            `.cbi-tab-disabled[data-tab="cbi-tachyon-${targetTabKey}"] a, ` +
            `.cbi-tab-disabled[data-tab="${targetTabKey}"] a, ` +
            `[data-tab="cbi-tachyon-${targetTabKey}"] > a, ` +
            `[data-tab="${targetTabKey}"] > a, ` +
            `li[data-tab="cbi-tachyon-${targetTabKey}"] a, ` +
            `li[data-tab="${targetTabKey}"] a`,
        );
        if (tabLink) {
          tabLink.click();
        }
      });
    }

    return rendered;
  },

  handleSaveApply: function (ev, mode) {
    const refreshUiState = function () {
      if (
        main.TachyonShellMethods &&
        typeof main.TachyonShellMethods.getUiState === 'function'
      ) {
        main.TachyonShellMethods.getUiState()
          .then((response) => {
            if (
              response?.success &&
              typeof main.applyUiStateToStore === 'function'
            ) {
              main.applyUiStateToStore(response.data);
            }
          })
          .catch(() => null);
      }
    };

    if (main.store && typeof main.store.set === 'function') {
      const servicesInfoWidget = main.store.get()?.servicesInfoWidget;
      if (servicesInfoWidget) {
        main.store.set({
          servicesInfoWidget: {
            ...servicesInfoWidget,
            data: {
              ...servicesInfoWidget.data,
              tachyonStatus: 'reloading',
            },
          },
        });
      }
    }

    return this.handleSave(ev)
      .then(() => ui.changes.apply(mode == '0'))
      .then(async (result) => {
        if (typeof fetch === 'function') {
          try {
            const planRes = await fetch('/api/core/reload-plan', {
              method: 'POST',
              credentials: 'same-origin',
              headers: { 'Content-Type': 'application/json' },
              body: '{}',
            });
            const plan = planRes.ok
              ? await planRes.json().catch(() => null)
              : null;
            if (plan && typeof plan === 'object') {
              const isNoop = plan.status === 'noop';
              const isHot =
                isNoop ||
                plan.status === 'hot_reload' ||
                plan.can_hot_reload === true ||
                plan.applied_without_disconnect === true ||
                plan.requires_restart === false;
              const notice = isNoop
                ? _(
                    'No changes require core restart (will apply seamlessly without disconnect)',
                  )
                : isHot
                  ? _('Changes will apply seamlessly without disconnect')
                  : _('Core restart required for applied changes');
              if (
                typeof ui !== 'undefined' &&
                typeof ui.addNotification === 'function'
              ) {
                ui.addNotification(
                  null,
                  E('p', {}, notice),
                  isHot ? 'info' : 'warning',
                );
              }
            }
          } catch (_planErr) {
            // non-blocking dry-run reload-plan preview
          }
        }
        if (
          main.TachyonShellMethods &&
          typeof main.TachyonShellMethods.serviceActionStart === 'function'
        ) {
          return main.TachyonShellMethods.serviceActionStart('reload')
            .then((reloadRes) => {
              if (reloadRes && reloadRes.success === false) {
                if (
                  typeof ui !== 'undefined' &&
                  typeof ui.addNotification === 'function'
                ) {
                  ui.addNotification(
                    null,
                    E(
                      'p',
                      {},
                      reloadRes.error || _('Failed to reload Tachyon service'),
                    ),
                    'warning',
                  );
                }
              }
              window.setTimeout(refreshUiState, 500);
              return result;
            })
            .catch((reloadErr) => {
              if (
                typeof ui !== 'undefined' &&
                typeof ui.addNotification === 'function'
              ) {
                ui.addNotification(
                  null,
                  E(
                    'p',
                    {},
                    reloadErr?.message || _('Failed to reload Tachyon service'),
                  ),
                  'warning',
                );
              }
              refreshUiState();
              return result;
            });
        }
        window.setTimeout(refreshUiState, 500);
        return result;
      })
      .catch((error) => {
        refreshUiState();
        throw error;
      });
  },

  addFooter: function () {
    return E('div', { style: 'display:none !important;' });
  },
};

export default view.extend(EntryPoint);
