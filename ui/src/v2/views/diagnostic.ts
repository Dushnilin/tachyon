// @ts-nocheck
/* eslint-disable */
import { baseclass, form, ui, uci, fs } from '../../runtime';
import * as main from '../main';
/* eslint-disable @typescript-eslint/no-explicit-any */

declare const main: any;

function createDiagnosticContent(section: any): void {
  const o = section.option(form.DummyValue, '_mount_node');
  o.rawhtml = true;
  o.cfgvalue = () => {
    main.DiagnosticTab.initController();
    return main.DiagnosticTab.render();
  };
}

const EntryPoint = {
  createDiagnosticContent,
};

export default baseclass.extend(EntryPoint);
