export interface SelectOption {
  value: string;
  label: string;
  disabled?: boolean;
}

export interface SelectProps {
  value: string;
  options: SelectOption[];
  onChange: (val: string) => void;
  disabled?: boolean;
  className?: string;
  id?: string;
}

export function Select({
  value,
  options,
  onChange,
  disabled = false,
  className,
  id,
}: SelectProps) {
  const hasVal = options.some((o) => o.value === value);
  return (
    <select
      id={id}
      class={['ty-select', className].filter(Boolean).join(' ')}
      value={value}
      disabled={disabled}
      onChange={(event) => {
        const target = event.currentTarget as HTMLSelectElement;
        onChange(target.value);
      }}
    >
      {!hasVal && value && <option value={value}>{value}</option>}
      {options.map((opt) => (
        <option key={opt.value} value={opt.value} disabled={opt.disabled}>
          {opt.label}
        </option>
      ))}
    </select>
  );
}
