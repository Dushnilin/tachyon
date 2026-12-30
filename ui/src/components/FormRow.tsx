import type { ComponentChildren } from 'preact';
import { Switch } from './Switch';

export interface FormRowProps {
  label: string;
  desc?: string;
  htmlFor?: string;
  className?: string;
  dataField?: string;
  children: ComponentChildren;
}

export function FormRow({ label, desc, htmlFor, className, dataField, children }: FormRowProps) {
  return (
    <div class={className ? `ty-form-row ${className}` : 'ty-form-row'} data-field={dataField}>
      {htmlFor ? (
        <label class="ty-form-row__label" for={htmlFor}>
          {label}
        </label>
      ) : (
        <div class="ty-form-row__label">{label}</div>
      )}
      <div class="ty-form-row__control">{children}</div>
      {desc && <div class="ty-form-row__desc">{desc}</div>}
    </div>
  );
}

export interface SwitchRowProps {
  label: string;
  desc?: string;
  checked: boolean;
  onChange: (next: boolean) => void;
  disabled?: boolean;
  id?: string;
}

export function SwitchRow({
  label,
  desc,
  checked,
  onChange,
  disabled,
  id,
}: SwitchRowProps) {
  return (
    <div class="ty-form-row ty-form-row--switch">
      {id ? (
        <label class="ty-form-row__label" for={id}>
          {label}
        </label>
      ) : (
        <div class="ty-form-row__label">{label}</div>
      )}
      <div class="ty-form-row__control">
        <Switch id={id} checked={checked} disabled={disabled} onChange={onChange} />
        {desc && <div class="ty-form-row__desc">{desc}</div>}
      </div>
    </div>
  );
}
