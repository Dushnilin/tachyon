import { tr } from '../../../i18n';
import { showToast } from '../../../store/toastStore';
import type { DoctorReportModalOptions } from '../modals/DoctorReportModal';
import type { RouteExplainModalOptions } from '../modals/RouteExplainModal';
import type { DiagnosticsModalOptions } from './diagnosticsModalState';

export const onModalOpenErr = (): void => {
  showToast(tr('Ошибка', 'Error'), 'error');
};

export function openRouteExplainModal(options?: RouteExplainModalOptions): void {
  void import('../modals/RouteExplainModal').then((m) => m.openRouteExplainModal(options)).catch(onModalOpenErr);
}

export function openServiceCheckModal(): void {
  void import('../modals/ServiceCheckModal').then((m) => m.openServiceCheckModal()).catch(onModalOpenErr);
}

export function openDoctorReportModal(options?: DoctorReportModalOptions): void {
  void import('../modals/DoctorReportModal').then((m) => m.openDoctorReportModal(options)).catch(onModalOpenErr);
}

export function openAddressesModal(): void {
  void import('../modals/AddressesModal').then((m) => m.openAddressesModal()).catch(onModalOpenErr);
}

export function openSupportModal(): void {
  void import('../modals/SupportModal').then((m) => m.openSupportModal()).catch(onModalOpenErr);
}

export function openSupportBundleModal(): void {
  void import('../modals/SupportBundleModal').then((m) => m.openSupportBundleModal()).catch(onModalOpenErr);
}

export function openDiagnosticsModal(options: DiagnosticsModalOptions): void {
  void import('../modals/UtilityModals').then((m) => m.openDiagnosticsModal(options)).catch(onModalOpenErr);
}

export function openViewLogsModal(): void {
  void import('../modals/UtilityModals').then((m) => m.openViewLogsModal()).catch(onModalOpenErr);
}

export function openCoreConfigModal(): void {
  void import('../modals/UtilityModals').then((m) => m.openCoreConfigModal()).catch(onModalOpenErr);
}

export function openGlobalCheckModal(): void {
  void import('../modals/UtilityModals').then((m) => m.openGlobalCheckModal()).catch(onModalOpenErr);
}

export function openPrometheusMetricsModal(): void {
  void import('../modals/UtilityModals').then((m) => m.openPrometheusMetricsModal()).catch(onModalOpenErr);
}
