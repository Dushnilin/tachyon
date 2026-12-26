// @ts-nocheck
/* eslint-disable */
import { baseclass, form } from '../../runtime';
import localDevices from './local_devices';
import * as main from '../main';
/* eslint-disable @typescript-eslint/no-explicit-any */

declare const localDevices: any;
declare const main: any;

function createMonitoringContent(section: any): void {
  const o = section.option(form.DummyValue, '_mount_node');
  o.rawhtml = true;
  o.cfgvalue = () => {
    main.MonitoringTab.initController({
      loadLocalDeviceChoices: localDevices.loadLocalDeviceChoices,
    });
    return main.MonitoringTab.render();
  };
}

const EntryPoint = {
  createMonitoringContent,
};

export default baseclass.extend(EntryPoint);
