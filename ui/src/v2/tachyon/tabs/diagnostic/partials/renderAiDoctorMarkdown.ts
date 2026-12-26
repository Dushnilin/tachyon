// @ts-nocheck
/* eslint-disable */
/* eslint-disable @typescript-eslint/no-explicit-any */
export type MarkdownTag =
  | 'code'
  | 'strong'
  | 'em'
  | 'ul'
  | 'h4'
  | 'h3'
  | 'li'
  | 'div';

export type MarkdownCreateEl = (
  tag: MarkdownTag,
  attrs?: Record<string, any>,
  children?: any,
) => any;

function parseInlineMarkdown(
  line: string,
  createEl: MarkdownCreateEl,
): Array<string | any> {
  const nodes: Array<string | any> = [];
  let i = 0;
  let plain = '';

  const flushPlain = () => {
    if (plain.length > 0) {
      nodes.push(plain);
      plain = '';
    }
  };

  while (i < line.length) {
    // Inline `code`
    if (line[i] === '`') {
      const end = line.indexOf('`', i + 1);
      if (end > i + 1) {
        flushPlain();
        nodes.push(
          createEl(
            'code',
            {
              style:
                'padding:1px 5px;border-radius:3px;background:rgba(128,128,128,0.16);font-family:monospace;font-size:11px;',
            },
            line.slice(i + 1, end),
          ),
        );
        i = end + 1;
        continue;
      }
    }

    // **bold**
    if (line.startsWith('**', i)) {
      const end = line.indexOf('**', i + 2);
      if (end > i + 2) {
        flushPlain();
        nodes.push(
          createEl(
            'strong',
            {},
            parseInlineMarkdown(line.slice(i + 2, end), createEl),
          ),
        );
        i = end + 2;
        continue;
      }
    }

    // _italic_ only at word/delimiter boundaries (avoid turning snake_case into italics)
    if (line[i] === '_') {
      const prevChar = i > 0 ? line[i - 1] : '';
      const isLeftBoundary = i === 0 || /[\s([{"'«]/.test(prevChar);
      if (isLeftBoundary) {
        let end = line.indexOf('_', i + 1);
        while (end !== -1) {
          const nextChar = end + 1 < line.length ? line[end + 1] : '';
          const isRightBoundary =
            end + 1 === line.length || /[\s)\]}.,:;!?"'»]/.test(nextChar);
          if (isRightBoundary && end > i + 1) {
            break;
          }
          end = line.indexOf('_', end + 1);
        }
        if (end > i + 1) {
          flushPlain();
          nodes.push(
            createEl(
              'em',
              {},
              parseInlineMarkdown(line.slice(i + 1, end), createEl),
            ),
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

export function renderAiDoctorMarkdown(
  report: string,
  createEl: MarkdownCreateEl,
): any[] {
  const lines = String(report || '').split(/\r?\n/);
  const out: any[] = [];
  let listItems: any[] = [];

  const flushList = () => {
    if (listItems.length > 0) {
      out.push(
        createEl(
          'ul',
          { style: 'margin:4px 0 8px 0;padding-left:18px;' },
          listItems,
        ),
      );
      listItems = [];
    }
  };

  for (const rawLine of lines) {
    const line = rawLine.trimEnd();
    const trimmed = line.trim();

    if (trimmed === '') {
      flushList();
      continue;
    }

    if (trimmed.startsWith('#### ')) {
      flushList();
      out.push(
        createEl(
          'h4',
          { style: 'margin:10px 0 4px 0;font-size:13px;font-weight:600;' },
          parseInlineMarkdown(trimmed.slice(5), createEl),
        ),
      );
      continue;
    }

    if (trimmed.startsWith('### ')) {
      flushList();
      out.push(
        createEl(
          'h3',
          { style: 'margin:2px 0 8px 0;font-size:14px;font-weight:700;' },
          parseInlineMarkdown(trimmed.slice(4), createEl),
        ),
      );
      continue;
    }

    if (trimmed.startsWith('- ') || trimmed.startsWith('* ')) {
      listItems.push(
        createEl(
          'li',
          { style: 'margin:2px 0;' },
          parseInlineMarkdown(trimmed.slice(2), createEl),
        ),
      );
      continue;
    }

    flushList();
    out.push(
      createEl(
        'div',
        { style: 'margin:3px 0;' },
        parseInlineMarkdown(trimmed, createEl),
      ),
    );
  }

  flushList();
  return out;
}
