/* @tachyon-full-only:start */
import type { ComponentChildren } from 'preact';

function parseInlineMarkdown(line: string, keyPrefix: string): ComponentChildren[] {
  const nodes: ComponentChildren[] = [];
  let i = 0;
  let plain = '';

  const flushPlain = () => {
    if (plain.length > 0) {
      nodes.push(plain);
      plain = '';
    }
  };

  while (i < line.length) {
    if (line[i] === '`') {
      const end = line.indexOf('`', i + 1);
      if (end > i + 1) {
        flushPlain();
        nodes.push(<code key={`${keyPrefix}-c-${i}`}>{line.slice(i + 1, end)}</code>);
        i = end + 1;
        continue;
      }
    }

    if (line.startsWith('**', i)) {
      const end = line.indexOf('**', i + 2);
      if (end > i + 2) {
        flushPlain();
        nodes.push(
          <strong key={`${keyPrefix}-b-${i}`}>
            {parseInlineMarkdown(line.slice(i + 2, end), `${keyPrefix}-b-${i}`)}
          </strong>,
        );
        i = end + 2;
        continue;
      }
    }

    if (line[i] === '_') {
      const prev = i > 0 ? line[i - 1] : '';
      const isLeft = i === 0 || /[\s([{"'«]/.test(prev);
      if (isLeft) {
        let end = line.indexOf('_', i + 1);
        while (end !== -1) {
          const next = end + 1 < line.length ? line[end + 1] : '';
          const isRight = end + 1 === line.length || /[\s)\]}.,:;!?"'»]/.test(next);
          if (isRight && end > i + 1) break;
          end = line.indexOf('_', end + 1);
        }
        if (end > i + 1) {
          flushPlain();
          nodes.push(
            <em key={`${keyPrefix}-i-${i}`}>
              {parseInlineMarkdown(line.slice(i + 1, end), `${keyPrefix}-i-${i}`)}
            </em>,
          );
          i = end + 1;
          continue;
        }
      }
    }

    plain += line[i];
    i += 1;
  }

  flushPlain();
  return nodes;
}

export function AiDoctorMarkdown({ report }: { report: string }) {
  const lines = String(report || '').split(/\r?\n/);
  const blocks: ComponentChildren[] = [];
  let listItems: ComponentChildren[] = [];
  let inFence = false;
  let fenceLines: string[] = [];

  const flushList = (keyIdx: number) => {
    if (listItems.length > 0) {
      blocks.push(
        <ul key={`ul-${keyIdx}`} style={{ margin: '4px 0 8px 0', paddingLeft: '18px' }}>
          {listItems}
        </ul>,
      );
      listItems = [];
    }
  };

  const flushFence = (keyIdx: number) => {
    if (fenceLines.length > 0) {
      blocks.push(<pre key={`pre-${keyIdx}`}>{fenceLines.join('\n')}</pre>);
      fenceLines = [];
    }
  };

  lines.forEach((rawLine, idx) => {
    const trimmed = rawLine.trimEnd().trim();

    if (trimmed.startsWith('```')) {
      flushList(idx);
      if (inFence) {
        flushFence(idx);
        inFence = false;
      } else {
        inFence = true;
      }
      return;
    }

    if (inFence) {
      fenceLines.push(rawLine);
      return;
    }

    if (trimmed === '') {
      flushList(idx);
      return;
    }

    if (trimmed.startsWith('#### ')) {
      flushList(idx);
      blocks.push(
        <h4 key={`h4-${idx}`} style={{ margin: '10px 0 4px 0', fontSize: '13px', fontWeight: 600 }}>
          {parseInlineMarkdown(trimmed.slice(5), `h4-${idx}`)}
        </h4>,
      );
      return;
    }

    if (trimmed.startsWith('### ')) {
      flushList(idx);
      blocks.push(
        <h3 key={`h3-${idx}`} style={{ margin: '2px 0 8px 0', fontSize: '14px', fontWeight: 700 }}>
          {parseInlineMarkdown(trimmed.slice(4), `h3-${idx}`)}
        </h3>,
      );
      return;
    }

    if (trimmed.startsWith('- ') || trimmed.startsWith('* ')) {
      listItems.push(
        <li key={`li-${idx}`} style={{ margin: '2px 0' }}>
          {parseInlineMarkdown(trimmed.slice(2), `li-${idx}`)}
        </li>,
      );
      return;
    }

    flushList(idx);
    blocks.push(
      <div key={`p-${idx}`} style={{ margin: '3px 0' }}>
        {parseInlineMarkdown(trimmed, `p-${idx}`)}
      </div>,
    );
  });

  flushList(lines.length);
  if (inFence) flushFence(lines.length);

  return <div class="ty-ai-md">{blocks}</div>;
}
/* @tachyon-full-only:end */
