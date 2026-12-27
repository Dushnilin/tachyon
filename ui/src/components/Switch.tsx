export interface SwitchProps {
  checked: boolean;
  onChange: (next: boolean) => void;
  disabled?: boolean;
  id?: string;
  label?: string;
}

export function Switch({
  checked,
  onChange,
  disabled = false,
  id,
  label,
}: SwitchProps) {
  return (
    <label class={`ty-switch${disabled ? ' is-disabled' : ''}`}>
      <input
        id={id}
        type="checkbox"
        role="switch"
        class="ty-switch__input"
        checked={checked}
        disabled={disabled}
        aria-checked={checked}
        onChange={(event) => {
          const target = event.currentTarget as HTMLInputElement;
          onChange(target.checked);
        }}
      />
      <span class="ty-switch__track" aria-hidden="true">
        <span class="ty-switch__thumb" />
      </span>
      {label !== undefined && <span class="ty-switch__label">{label}</span>}
    </label>
  );
}
