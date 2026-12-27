import { tr } from '../../../i18n';
import { showToast } from '../../../store/toastStore';
import type { DoctorReportModalOptions } from '../modals/DoctorReportModal';
import type { RouteExplainModalOptions } from '../modals/RouteExplainModal';
import type { DiagnosticsModalOptions } from './diagnosticsModalState';

export function openRouteExplainModal(options?: RouteExplainModalOptions): void {
  void import('../modals/RouteExplainModal')
    .then((mod) => mod.openRouteExplainModal(options))
    .catch(() => showToast(tr('Не удалось открыть трассировку', 'Failed to open route explainer'), 'error'));
}

export function openServiceCheckModal(): void {
  void import('../modals/ServiceCheckModal')
    .then((mod) => mod.openServiceCheckModal())
    .catch(() => showToast(tr('Не удалось открыть проверку сервисов', 'Failed to open service check'), 'error'));
}

export function openDoctorReportModal(options?: DoctorReportModalOptions): void {
  void import('../modals/DoctorReportModal')
    .then((mod) => mod.openDoctorReportModal(options))
    .catch(() => showToast(tr('Не удалось открыть отчёт Doctor', 'Failed to open Doctor report'), 'error'));
}

export function openAddressesModal(): void {
  void import('../modals/AddressesModal')
    .then((mod) => mod.openAddressesModal())
    .catch(() => showToast(tr('Не удалось открыть адреса', 'Failed to open Address Health'), 'error'));
}

export function openSupportModal(): void {
  void import('../modals/SupportModal')
    .then((mod) => mod.openSupportModal())
    .catch(() => showToast(tr('Не удалось открыть окно поддержки', 'Failed to open Support modal'), 'error'));
}

export function openSupportBundleModal(): void {
  void import('../modals/SupportBundleModal')
    .then((mod) => mod.openSupportBundleModal())
    .catch(() => showToast(tr('Не удалось открыть пакет поддержки', 'Failed to open Support Bundle'), 'error'));
}

export function openDiagnosticsModal(options: DiagnosticsModalOptions): void {
  void import('../modals/UtilityModals')
    .then((mod) => mod.openDiagnosticsModal(options))
    .catch(() => showToast(tr('Не удалось открыть диагностику', 'Failed to open Diagnostics'), 'error'));
}

export function openViewLogsModal(): void {
  void import('../modals/UtilityModals')
    .then((mod) => mod.openViewLogsModal())
    .catch(() => showToast(tr('Не удалось открыть журнал', 'Failed to open Logs'), 'error'));
}

export function openCoreConfigModal(): void {
  void import('../modals/UtilityModals')
    .then((mod) => mod.openCoreConfigModal())
    .catch(() => showToast(tr('Не удалось открыть конфигурацию ядра', 'Failed to open Core Config'), 'error'));
}

export function openGlobalCheckModal(): void {
  void import('../modals/UtilityModals')
    .then((mod) => mod.openGlobalCheckModal())
    .catch(() => showToast(tr('Не удалось открыть Global Check', 'Failed to open Global Check'), 'error'));
}

export function openPrometheusMetricsModal(): void {
  void import('../modals/UtilityModals')
    .then((mod) => mod.openPrometheusMetricsModal())
    .catch(() => showToast(tr('Не удалось открыть метрики Prometheus', 'Failed to open Prometheus metrics'), 'error'));
}
