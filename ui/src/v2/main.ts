// @ts-nocheck
/* eslint-disable */
import { baseclass, fs, uci, ui, rpc } from '../runtime';

if (typeof structuredClone !== 'function')
  globalThis.structuredClone = (obj) => JSON.parse(JSON.stringify(obj));

// Bridge LuCI lexical module variables onto globalThis so helper modules can access them reliably
const _g = globalThis as Record<string, unknown>;
if (typeof uci !== 'undefined' && !_g.uci) _g.uci = uci;
if (typeof ui !== 'undefined' && !_g.ui) _g.ui = ui;
if (typeof fs !== 'undefined' && !_g.fs) _g.fs = fs;
if (typeof rpc !== 'undefined' && !_g.rpc) _g.rpc = rpc;

export {
  isIPv4,
  isIPv6,
  isIPv6WithZone,
  validateIP,
  validateIPWithZone,
} from './validators/validateIp';
export {
  normalizeDomainRuleText,
  toAsciiDomain,
  validateDomain,
} from './validators/validateDomain';
export { validateCoreRegex } from './validators/validateRegex';
export { validateDNS } from './validators/validateDns';
export { validateUrl } from './validators/validateUrl';
export { validatePath } from './validators/validatePath';
export {
  cidrsOverlap,
  parseCidrRange,
  validateCidr,
  validateSubnet,
} from './validators/validateSubnet';
export {
  formatHostForUri,
  parseHostPort,
  splitHostPort,
  unbracketHost,
} from './validators/hostPort';
export { bulkValidate } from './validators/bulkValidate';
export { validateOutboundJson } from './validators/validateOutboundJson';
export { validateProxyUrl } from './validators/validateProxyUrl';
export {
  compactVpnUri,
  isAmneziaPremiumVpnKey,
  splitAmneziaTextEntries,
  supportsVpnUrl,
  validateAmneziaPremiumVpnUrl,
  validateVpnUrl,
} from './validators/validateVpnUrl';
export {
  applyAmneziaConfTextUpdate,
  applyAmneziaFileUpload,
  dedupeAmneziaEntries,
  detectAwgVersionFromConf,
  extractWarpAwgFields,
  parseAmneziaEntryMeta,
  parseAwgConfigText,
  promoteAmneziaEntryToPrimary,
  removeAmneziaEntryAt,
  splitWgAddresses,
} from './helpers/amneziaConfigList';
export {
  applyMasqueBatchImportToSource,
  buildMasqueEntryFromScalarFields,
  computeMasqueNodeRenames,
  decodeStrictBase64,
  dedupeMasqueEntries,
  deriveMasqueNodeNameFromFilename,
  extractMasqueEntries,
  extractMasqueNodeNames,
  extractPortFromMasqueFilename,
  formatMasqueEffectiveTag,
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
  translateMasqueErrorReason,
  updateMasqueEntryAt,
  validateMasqueEntry,
} from './helpers/masqueConfigList';
export { parseValueList } from './helpers/parseValueList';
export {
  FALLBACK_SERVICE_CATALOG,
  WARP_AUTO_AWG20_DEFAULTS,
  WARP_AUTO_AWG31_DEFAULTS,
  WARP_AUTO_DEFAULT_AWG_I1,
  WARP_AUTO_DEFAULT_MASQUE_SNI,
  WARP_AUTO_OVERRIDE_OPTION_KEYS,
  buildDeployPayload,
  classifyServiceBadge,
  filterServiceCatalog,
  formatServiceCsv,
  formatWarpAutoAwgDefaultsSummary,
  formatWarpAutoErrorBanner,
  getWarpAutoAwgPlaceholders,
  getWarpAutoTransportVisibility,
  normalizeWarpAutoProtocol,
  parseServiceCsv,
  summarizePoolServiceMatches,
  validateWarpAutoAwgHInput,
  validateWarpAutoHostname,
  validateWarpAutoOverrideInt,
} from './helpers/warpAutoServiceUi';
export {
  buildStreamWebUrl,
  formatStreamCacheSize,
  normalizeStreamPortInput,
  normalizeStreamSettingsInput,
  summarizeStreamStatus,
} from './helpers/streamStatusUi';
export { getProxyUrlName } from './helpers/getProxyUrlName';
export { formatOutboundType } from './helpers/formatOutboundType';
export { getProxyUrlTransport } from './helpers/getProxyUrlTransport';
export {
  isDynamicTelemetrySegment,
  stripDynamicServerTelemetry,
  serverFilterNameMatches,
} from './helpers/serverFilterName';
export { injectGlobalStyles } from './helpers/injectGlobalStyles';
export { applyAutofillProtection } from './helpers/applyAutofillProtection';
export { showToast } from './helpers/showToast';
export { getClashUIUrl } from './helpers/getClashApiUrl';
export {
  attachCommunityListPicker,
  COMMUNITY_LIST_SUPERSETS,
  createInteractiveHintBanner,
  getSubsumedCommunityLists,
  parseCommunityHint,
} from './helpers/communityListPicker';
export {
  attachSearchableCheckboxMultiSelect,
  attachSearchableMultiSelectToOption,
  createSearchableCheckboxMultiSelect,
  normalizeMultiSelectChoices,
} from './helpers/searchableCheckboxMultiSelect';
export {
  createKeeneticPolicyDynamicListWidget,
  invalidateKeeneticPolicyChoices,
  normalizeKeeneticPolicyPayload,
  policyChoiceLabel,
} from './helpers/keeneticPolicyChoices';
export {
  attachPriorityTiersEditor,
  reorderPriorityTierValues,
  resolvePriorityTierDescriptor,
  resolvePriorityTierInheritance,
} from './helpers/priorityTiersEditor';
export { TachyonShellMethods } from './tachyon/methods/shell';
export { coreService } from './tachyon/services/core.service';
export { store } from './tachyon/services/store.service';
export { applyUiStateToStore } from './tachyon/services/uiState.service';
export { DashboardTab } from './tachyon/tabs/dashboard';
export {
  DASHBOARD_PRESETS,
  DASHBOARD_WIDGET_CATALOG,
  applyDashboardLayoutToDom,
  applyDashboardPreset,
  getDashboardLayoutConfig,
  openDashboardCustomizeModal,
  renderDashboardLayoutSettingsPanel,
  saveDashboardLayoutConfig,
  syncDashboardLayoutFromRouterPrefs,
} from './tachyon/tabs/dashboard/dashboardLayout';
export { hydrateRouterUiPrefs } from './tachyon/helpers/uiPrefs';
export {
  navigateToServerInbound,
  openServerClientsModalForSection,
  openServerInfoModalForSection,
  registerServerSectionController,
  renderInboundServersDashboardWidget,
  renderServerTabInboundsOverview,
} from './tachyon/tabs/dashboard/inboundServers';
export { DiagnosticTab } from './tachyon/tabs/diagnostic';
export { MonitoringTab } from './tachyon/tabs/monitoring';
export { UpdatesTab } from './tachyon/tabs/updates';
export { qrMakeMatrix, qrPenaltyScore, qrSvgDataUri } from './helpers/qr';
export { renderClientHelloSliceVisualizer } from './helpers/clientHelloVisualizer';
export {
  renderDnsBenchmarkModal,
  renderStrategyFuzzerModal,
  renderSpeedtestModal,
  renderMtuScanModal,
} from './tachyon/tabs/diagnostic/partials';
export { renderPanelAuthSettingsCard } from './tachyon/panelAuthCard';
export {
  renderThemeSettingsCard,
  openCustomThemeModal,
} from './tachyon/themes/themeControls';
export { applyThemeToDocument } from './tachyon/themes/themeCatalog';
export { openCommandPalette } from './tachyon/commandPalette';
export {
  mountLanguageSelector,
  TACHYON_LANGUAGES,
} from './tachyon/languageSelector';
export {
  activateAppShellNavKey,
  mountTachyonAppShell,
  refreshTachyonAppShell,
  installModalHeaderCloseEnhancements,
  getUiMode,
  setUiMode,
  getSidebarPos,
  setSidebarPos,
  getLayoutWidth,
  setLayoutWidth,
  getSidebarCollapsed,
  setSidebarCollapsed,
  getTopbarCollapsed,
  setTopbarCollapsed,
  getSavedActiveNavKey,
  saveActiveNavKey,
  setShellRestoringTab,
  setActiveShellNavKey,
} from './tachyon/appShell';
export { openConnectionWizardModal } from './tachyon/connectionWizard';
export { isTabVisibleInUci } from './tachyon/helpers/tabVisibility';
export {
  getBuildEdition,
  getEditionCapabilities,
  getRuntimeEdition,
  hasEditionFeature,
  isLightEdition,
  isTabAllowedInEdition,
} from './tachyon/helpers/edition';
export { detectOutboundCountry } from './tachyon/helpers/country';
export {
  SMART_DETECT_AUTO_COLLAPSE_THRESHOLD,
  SMART_DETECT_RENDER_LIMIT,
  collectSmartDetectDomains,
  filterSmartDetectDomains,
  summarizeSmartDetectSections,
} from './tachyon/helpers/smartDetectDomains';
export { formatSnapshotStamp } from './helpers/formatSnapshotStamp';
export {
  extractRawTvPairingDigits,
  formatPlaybackSeconds,
  formatTvDeviceStatus,
  normalizeTvPairingCode,
  parseChannelWhitelist,
  TV_SKIP_CATEGORIES,
} from './helpers/tvSkipUi';
export {
  formatPlatformBadge,
  getPlatformInfo,
  isEntwarePlatform,
  isKeeneticPlatform,
  isOpenWrtOnlyFixCode,
  isOpenWrtOnlyNotice,
  validateEntwareDnsPort,
} from './tachyon/helpers/platformInfo';
export { mountTachyonStudioDeck } from './tachyon/studioDeck';
export {
  renderTachyonLogoSvg,
  renderTachyonDuckMascotSvg,
} from './icons/duckMascot';
export * from './icons';
export {
  BOOTSTRAP_DNS_SERVER_OPTIONS,
  DEFAULT_LATENCY_TEST_URL,
  DNS_SERVERS_BY_PROTOCOL,
  DOMAIN_LIST_HINTS,
  DOMAIN_LIST_OPTIONS,
  LATENCY_TEST_URL_OPTIONS,
  TACHYON_ACTION_PROVIDERS_AVAILABILITY_EVENT,
  TACHYON_UCI_PACKAGE,
} from './constants';
