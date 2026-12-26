// @ts-nocheck
/* eslint-disable */
import { baseclass, form, ui, uci, fs } from '../../runtime';
import * as main from '../main';
/* eslint-disable @typescript-eslint/no-explicit-any */

declare const main: any;

function createUpdatesContent(section: any): void {
  const o = section.option(form.DummyValue, '_mount_node');
  o.rawhtml = true;
  o.cfgvalue = () => {
    main.UpdatesTab.initController();
    return main.UpdatesTab.render();
  };
}

const EntryPoint = {
  createUpdatesContent,
};

export default baseclass.extend(EntryPoint);
