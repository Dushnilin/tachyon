import { useEffect, useState } from 'preact/hooks';
import { parseLineList } from './types';

export interface LinesTextareaProps {
  values: string[];
  onChange: (next: string[]) => void;
  rows?: number;
  placeholder?: string;
  className?: string;
  dataField?: string;
}

export function LinesTextarea({
  values,
  onChange,
  rows = 3,
  placeholder,
  className = 'ty-textarea mono',
  dataField,
}: LinesTextareaProps) {
  const [rawText, setRawText] = useState(() => values.join('\n'));

  useEffect(() => {
    const joined = values.join('\n');
    if (parseLineList(rawText).join('\n') !== joined) {
      setRawText(joined);
    }
  }, [values, rawText]);

  return (
    <textarea
      class={className}
      rows={rows}
      data-field={dataField}
      value={rawText}
      placeholder={placeholder}
      onInput={(e) => {
        const val = (e.currentTarget as HTMLTextAreaElement).value;
        setRawText(val);
        onChange(parseLineList(val));
      }}
    />
  );
}
