import { useEffect, useId, useMemo, useRef, useState } from 'preact/hooks';

export interface ComboboxOption {
  value: string;
  label: string;
}

export interface ComboboxProps {
  id?: string;
  value: string;
  onChange: (next: string) => void;
  options: ComboboxOption[] | Record<string, string>;
  placeholder?: string;
  disabled?: boolean;
  className?: string;
  ariaLabel?: string;
  onOpen?: () => void;
  listDataAttr?: string;
  inputDataField?: string;
}

function normalizeOptions(options: ComboboxOption[] | Record<string, string>): ComboboxOption[] {
  if (Array.isArray(options)) return options;
  return Object.entries(options).map(([value, label]) => ({ value, label: label || value }));
}

export function Combobox({
  id,
  value,
  onChange,
  options,
  placeholder,
  disabled = false,
  className,
  ariaLabel,
  onOpen,
  listDataAttr,
  inputDataField,
}: ComboboxProps) {
  const autoId = useId();
  const listId = `${id ?? autoId}-listbox`;
  const wrapRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const skipFocusOpenRef = useRef(false);
  const [open, setOpen] = useState(false);
  const [filterText, setFilterText] = useState('');
  const [activeIndex, setActiveIndex] = useState(-1);
  const [listStyle, setListStyle] = useState<Record<string, string | number>>({});

  const normalized = useMemo(() => normalizeOptions(options), [options]);

  const filtered = useMemo(() => {
    const q = filterText.trim().toLowerCase();
    if (!q) return normalized;
    return normalized.filter(
      (opt) => opt.value.toLowerCase().includes(q) || opt.label.toLowerCase().includes(q),
    );
  }, [normalized, filterText]);

  const updatePosition = () => {
    const el = inputRef.current;
    if (!el) return;
    const rect = el.getBoundingClientRect();
    const spaceBelow = window.innerHeight - rect.bottom - 8;
    const spaceAbove = rect.top - 8;
    const flipUp = spaceBelow < 200 && spaceAbove > spaceBelow;
    const maxHeight = Math.max(120, Math.min(240, flipUp ? spaceAbove : spaceBelow));
    setListStyle({
      left: `${rect.left}px`,
      width: `${rect.width}px`,
      maxHeight: `${maxHeight}px`,
      ...(flipUp
        ? { bottom: `${window.innerHeight - rect.top + 4}px`, top: 'auto' }
        : { top: `${rect.bottom + 4}px`, bottom: 'auto' }),
    });
  };

  useEffect(() => {
    if (!open) return;
    updatePosition();
    const onDocClick = (ev: MouseEvent) => {
      if (wrapRef.current && !wrapRef.current.contains(ev.target as Node)) {
        setOpen(false);
        setFilterText('');
      }
    };
    const onReposition = () => updatePosition();
    document.addEventListener('mousedown', onDocClick);
    window.addEventListener('scroll', onReposition, true);
    window.addEventListener('resize', onReposition);
    return () => {
      document.removeEventListener('mousedown', onDocClick);
      window.removeEventListener('scroll', onReposition, true);
      window.removeEventListener('resize', onReposition);
    };
  }, [open]);

  const openAll = () => {
    if (disabled) return;
    setFilterText('');
    setActiveIndex(-1);
    updatePosition();
    setOpen(true);
    onOpen?.();
  };

  const pick = (nextVal: string) => {
    onChange(nextVal);
    setOpen(false);
    setFilterText('');
    setActiveIndex(-1);
  };

  return (
    <div
      ref={wrapRef}
      class={['ty-combobox', className].filter(Boolean).join(' ')}
      onFocusOut={(ev) => {
        const next = ev.relatedTarget as Node | null;
        if (open && (!next || !wrapRef.current?.contains(next))) {
          setOpen(false);
          setFilterText('');
        }
      }}
    >
      <div class="ty-combobox__ctrl">
        <input
          ref={inputRef}
          id={id}
          type="text"
          class="ty-input ty-combobox__input"
          data-field={inputDataField}
          value={value}
          placeholder={placeholder}
          disabled={disabled}
          aria-label={ariaLabel}
          role="combobox"
          aria-expanded={open}
          aria-controls={open ? listId : undefined}
          aria-autocomplete="list"
          autoComplete="off"
          onFocus={() => {
            if (skipFocusOpenRef.current) {
              skipFocusOpenRef.current = false;
              return;
            }
            if (!open && normalized.length > 0) openAll();
          }}
          onInput={(ev) => {
            const next = (ev.currentTarget as HTMLInputElement).value;
            onChange(next);
            setFilterText(next);
            setActiveIndex(-1);
            if (!open && normalized.length > 0) {
              setOpen(true);
              onOpen?.();
            }
          }}
          onKeyDown={(ev) => {
            if (ev.key === 'ArrowDown') {
              ev.preventDefault();
              if (!open) {
                openAll();
              } else if (filtered.length > 0) {
                setActiveIndex((i) => (i + 1) % filtered.length);
              }
            } else if (ev.key === 'ArrowUp' && open && filtered.length > 0) {
              ev.preventDefault();
              setActiveIndex((i) => (i <= 0 ? filtered.length - 1 : i - 1));
            } else if (ev.key === 'Enter' && open && activeIndex >= 0 && filtered[activeIndex]) {
              ev.preventDefault();
              pick(filtered[activeIndex].value);
            } else if (ev.key === 'Escape' && open) {
              ev.preventDefault();
              setOpen(false);
              setFilterText('');
            } else if (ev.key === 'Tab' && open) {
              setOpen(false);
              setFilterText('');
            }
          }}
        />
        <button
          type="button"
          class="ty-combobox__toggle"
          disabled={disabled || normalized.length === 0}
          tabIndex={-1}
          aria-label="Toggle options"
          onMouseDown={(ev) => ev.preventDefault()}
          onClick={() => {
            if (open) {
              setOpen(false);
              setFilterText('');
            } else {
              skipFocusOpenRef.current = true;
              inputRef.current?.focus();
              skipFocusOpenRef.current = false;
              openAll();
            }
          }}
        >
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <path d="m6 9 6 6 6-6" />
          </svg>
        </button>
      </div>
      {open && filtered.length > 0 && (
        <ul
          id={listId}
          role="listbox"
          class="ty-combobox__list"
          style={listStyle}
          {...(listDataAttr ? { [listDataAttr]: '' } : {})}
        >
          {filtered.map((opt, idx) => {
            const selected = opt.value === value;
            const active = idx === activeIndex;
            const showSub = opt.value !== '' && opt.label !== opt.value;
            return (
              <li
                key={`${opt.value}-${idx}`}
                role="option"
                aria-selected={selected}
                class={`ty-combobox__opt${selected ? ' is-selected' : ''}${active ? ' is-active' : ''}`}
                onMouseDown={(ev) => {
                  ev.preventDefault();
                  pick(opt.value);
                }}
              >
                <span class="ty-combobox__opt-label">{opt.label}</span>
                {showSub && <span class="ty-combobox__opt-val mono">{opt.value}</span>}
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}
