//! Pure-Rust YAML 1.2 parser, canonical emitter, comment-preserving CST patcher,
//! and `Tachyon Config v1` (`schema: tachyon/v1`) helpers for `tachyon`.

#![allow(dead_code)]

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use serde_json::{Map, Number, Value};

pub const SCHEMA_V1_ID: &str = "tachyon/v1";

pub const DATA_PLANE_TOP_KEYS: &[&str] = &[
    "schema",
    "log",
    "api",
    "state",
    "profiles",
    "sources",
    "listeners",
    "upstreams",
    "dns",
    "routing",
    "system",
];

pub const CONTROL_PLANE_TOP_KEYS: &[&str] = &[
    "meta", "router", "devices", "policies", "panel", "telegram", "desktop",
];

const MAX_YAML_DEPTH: usize = 64;
const MAX_ALIAS_EXPANSIONS: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YamlError {
    pub line: usize,
    pub col: usize,
    pub message: String,
    pub snippet: String,
}

impl std::fmt::Display for YamlError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.snippet.is_empty() {
            write!(f, "line {}:{}: {}", self.line, self.col, self.message)
        } else {
            let caret_pad = " ".repeat(self.col.saturating_sub(1));
            write!(
                f,
                "line {}:{}: {}\n  |\n  | {}\n  | {}^",
                self.line, self.col, self.message, self.snippet, caret_pad
            )
        }
    }
}

impl std::error::Error for YamlError {}

#[derive(Debug, Clone)]
struct LineInfo<'a> {
    line_no: usize,
    byte_start: usize,
    byte_end: usize,
    raw: &'a str,
    indent: usize,
    code: &'a str,
    code_col: usize,
    is_blank_or_comment: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChompMode {
    Clip,
    Strip,
    Keep,
}

struct Parser<'a> {
    src: &'a str,
    lines: Vec<LineInfo<'a>>,
    anchors: HashMap<String, Value>,
    alias_expansions: usize,
}

fn build_error(src: &str, line_no: usize, col: usize, message: impl Into<String>) -> YamlError {
    let snippet = src
        .lines()
        .nth(line_no.saturating_sub(1))
        .unwrap_or("")
        .trim_end_matches('\r')
        .to_string();
    YamlError {
        line: line_no.max(1),
        col: col.max(1),
        message: message.into(),
        snippet,
    }
}

fn strip_comment_outside_quotes(raw: &str) -> &str {
    let bytes = raw.as_bytes();
    let mut in_single = false;
    let mut in_double = false;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if in_double && b == b'\\' {
            i = (i + 2).min(bytes.len());
            continue;
        }
        if b == b'\'' && !in_double {
            if in_single && i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                i += 2;
                continue;
            }
            in_single = !in_single;
        } else if b == b'"' && !in_single {
            in_double = !in_double;
        } else if b == b'#'
            && !in_single
            && !in_double
            && (i == 0 || bytes[i - 1].is_ascii_whitespace())
        {
            return raw[..i].trim_end();
        }
        i += 1;
    }
    raw.trim_end()
}

fn scan_lines(src: &str) -> Result<Vec<LineInfo<'_>>, YamlError> {
    let mut out = Vec::new();
    let bytes = src.as_bytes();
    let mut pos = 0usize;
    let mut line_no = 1usize;

    if src.starts_with('\u{FEFF}') {
        pos = '\u{FEFF}'.len_utf8();
    }

    while pos <= bytes.len() {
        if pos == bytes.len() {
            break;
        }
        let line_start = pos;
        let mut line_end = pos;
        while line_end < bytes.len() && bytes[line_end] != b'\n' {
            line_end += 1;
        }
        let mut raw_slice = &src[line_start..line_end];
        if let Some(stripped) = raw_slice.strip_suffix('\r') {
            raw_slice = stripped;
        }
        let indent = raw_slice.bytes().take_while(|&b| b == b' ').count();
        if raw_slice.as_bytes().get(indent) == Some(&b'\t') {
            return Err(build_error(
                src,
                line_no,
                indent + 1,
                "tabs are not allowed for YAML indentation (use spaces)",
            ));
        }

        let after_indent = &raw_slice[indent..];
        let code = strip_comment_outside_quotes(after_indent);
        let is_blank_or_comment = code.is_empty();

        out.push(LineInfo {
            line_no,
            byte_start: line_start,
            byte_end: line_end,
            raw: raw_slice,
            indent,
            code,
            code_col: indent + 1,
            is_blank_or_comment,
        });

        if line_end < bytes.len() && bytes[line_end] == b'\n' {
            pos = line_end + 1;
            line_no += 1;
        } else {
            break;
        }
    }
    Ok(out)
}

pub fn parse_yaml(src: &str) -> Result<Value, YamlError> {
    let lines = scan_lines(src)?;
    let mut parser = Parser {
        src,
        lines,
        anchors: HashMap::new(),
        alias_expansions: 0,
    };

    let mut meaningful = Vec::new();
    let mut idx = 0usize;
    let mut started_doc = false;
    while idx < parser.lines.len() {
        let l = &parser.lines[idx];
        if l.is_blank_or_comment {
            idx += 1;
            continue;
        }
        if l.indent == 0 && (l.code == "---" || l.code.starts_with("--- ")) {
            if !started_doc {
                started_doc = true;
                idx += 1;
                continue;
            } else {
                break;
            }
        }
        if l.indent == 0 && l.code == "..." {
            break;
        }
        if l.indent == 0 && l.code.starts_with('%') {
            idx += 1;
            continue;
        }
        meaningful.push(idx);
        idx += 1;
    }

    if meaningful.is_empty() {
        return Ok(Value::Object(Map::new()));
    }

    let first_idx = meaningful[0];
    let last_idx = *meaningful.last().unwrap();
    let first = &parser.lines[first_idx];

    let val = if first.code.starts_with("- ") || first.code == "-" {
        let mut cursor = first_idx;
        let arr = parser.parse_sequence(&mut cursor, last_idx + 1, first.indent, 0)?;
        Value::Array(arr)
    } else if first.code.starts_with('{') || first.code.starts_with('[') {
        let (v, end_idx) = parser.parse_multiline_flow(first_idx, last_idx + 1, 0)?;
        for check in (end_idx + 1)..=last_idx {
            if !parser.lines[check].is_blank_or_comment {
                return Err(build_error(
                    parser.src,
                    parser.lines[check].line_no,
                    parser.lines[check].code_col,
                    "unexpected trailing content after flow root",
                ));
            }
        }
        v
    } else if split_key_value(first.code).is_some() {
        let mut cursor = first_idx;
        let map = parser.parse_mapping(&mut cursor, last_idx + 1, first.indent, 0)?;
        Value::Object(map)
    } else {
        let v = parser.parse_inline_value(first.code, first.line_no, first.code_col, 0)?;
        if let Some(&rest_i) = meaningful.get(1) {
            let r = &parser.lines[rest_i];
            return Err(build_error(
                parser.src,
                r.line_no,
                r.code_col,
                "unexpected line after scalar root document",
            ));
        }
        v
    };

    Ok(val)
}

impl<'a> Parser<'a> {
    fn next_meaningful(&self, mut idx: usize, end: usize) -> usize {
        while idx < end && self.lines[idx].is_blank_or_comment {
            idx += 1;
        }
        idx
    }

    fn err(&self, line_no: usize, col: usize, msg: impl Into<String>) -> YamlError {
        build_error(self.src, line_no, col, msg)
    }

    fn parse_mapping(
        &mut self,
        cursor: &mut usize,
        end: usize,
        expected_indent: usize,
        depth: usize,
    ) -> Result<Map<String, Value>, YamlError> {
        if depth >= MAX_YAML_DEPTH {
            let line = self.lines.get(*cursor).map_or(1, |l| l.line_no);
            return Err(self.err(line, 1, "maximum YAML nesting depth exceeded"));
        }
        let mut map = Map::new();
        let mut deferred_merges: Vec<Value> = Vec::new();

        loop {
            *cursor = self.next_meaningful(*cursor, end);
            if *cursor >= end {
                break;
            }
            let line_idx = *cursor;
            let line = &self.lines[line_idx];
            if line.indent < expected_indent {
                break;
            }
            if line.indent > expected_indent {
                return Err(self.err(
                    line.line_no,
                    line.code_col,
                    format!(
                        "unexpected indentation (expected {} spaces, found {})",
                        expected_indent, line.indent
                    ),
                ));
            }
            if line.code == "-" || line.code.starts_with("- ") {
                break;
            }
            let Some((raw_key, raw_val)) = split_key_value(line.code) else {
                return Err(self.err(
                    line.line_no,
                    line.code_col,
                    format!("expected 'key: value' mapping entry, got '{}'", line.code),
                ));
            };
            let key = unquote_scalar(raw_key, line.line_no, line.code_col, self.src)?;
            let line_no = line.line_no;
            let val_col = line.code_col + raw_key.len() + 1;
            let (anchor_opt, val_rest) = strip_anchor_prefix(raw_val);

            let val = if let Some(chomp) = parse_block_scalar_header(val_rest) {
                let (s, next_cursor) =
                    self.parse_block_scalar(line_idx + 1, end, expected_indent, chomp, line_no)?;
                *cursor = next_cursor;
                Value::String(s)
            } else if !val_rest.is_empty() {
                if starts_unclosed_flow(val_rest) {
                    let (v, end_flow_idx) = self.parse_multiline_flow(line_idx, end, depth + 1)?;
                    *cursor = end_flow_idx + 1;
                    v
                } else {
                    let v = self.parse_inline_value(val_rest, line_no, val_col, depth + 1)?;
                    *cursor = line_idx + 1;
                    v
                }
            } else {
                let next_idx = self.next_meaningful(line_idx + 1, end);
                if next_idx < end {
                    let next_line = &self.lines[next_idx];
                    if next_line.indent > expected_indent {
                        if next_line.code == "-" || next_line.code.starts_with("- ") {
                            let mut sub_cur = next_idx;
                            let arr = self.parse_sequence(
                                &mut sub_cur,
                                end,
                                next_line.indent,
                                depth + 1,
                            )?;
                            *cursor = sub_cur;
                            Value::Array(arr)
                        } else if next_line.code.starts_with('{') || next_line.code.starts_with('[')
                        {
                            let (v, end_flow_idx) =
                                self.parse_multiline_flow(next_idx, end, depth + 1)?;
                            *cursor = end_flow_idx + 1;
                            v
                        } else if split_key_value(next_line.code).is_some() {
                            let mut sub_cur = next_idx;
                            let sub_map =
                                self.parse_mapping(&mut sub_cur, end, next_line.indent, depth + 1)?;
                            *cursor = sub_cur;
                            Value::Object(sub_map)
                        } else {
                            let v = self.parse_inline_value(
                                next_line.code,
                                next_line.line_no,
                                next_line.code_col,
                                depth + 1,
                            )?;
                            *cursor = next_idx + 1;
                            v
                        }
                    } else if next_line.indent == expected_indent
                        && (next_line.code == "-" || next_line.code.starts_with("- "))
                    {
                        let mut sub_cur = next_idx;
                        let arr =
                            self.parse_sequence(&mut sub_cur, end, expected_indent, depth + 1)?;
                        *cursor = sub_cur;
                        Value::Array(arr)
                    } else {
                        *cursor = line_idx + 1;
                        Value::Null
                    }
                } else {
                    *cursor = line_idx + 1;
                    Value::Null
                }
            };

            if let Some(anchor) = anchor_opt {
                self.anchors.insert(anchor.to_string(), val.clone());
            }

            if key == "<<" {
                deferred_merges.push(val);
            } else {
                map.insert(key, val);
            }
        }

        for merge_val in deferred_merges {
            apply_yaml_merge(&mut map, &merge_val);
        }
        Ok(map)
    }

    fn parse_sequence(
        &mut self,
        cursor: &mut usize,
        end: usize,
        expected_indent: usize,
        depth: usize,
    ) -> Result<Vec<Value>, YamlError> {
        if depth >= MAX_YAML_DEPTH {
            let line = self.lines.get(*cursor).map_or(1, |l| l.line_no);
            return Err(self.err(line, 1, "maximum YAML nesting depth exceeded"));
        }
        let mut arr = Vec::new();

        loop {
            *cursor = self.next_meaningful(*cursor, end);
            if *cursor >= end {
                break;
            }
            let line_idx = *cursor;
            let line = &self.lines[line_idx];
            if line.indent < expected_indent {
                break;
            }
            if line.indent > expected_indent {
                return Err(self.err(
                    line.line_no,
                    line.code_col,
                    format!(
                        "unexpected sequence indentation (expected {} spaces, found {})",
                        expected_indent, line.indent
                    ),
                ));
            }
            if !(line.code == "-" || line.code.starts_with("- ")) {
                break;
            }

            let after_dash = line.code[1..].trim_start();
            let dash_offset = expected_indent + (line.code.len() - after_dash.len());
            let line_no = line.line_no;

            let val = if after_dash.is_empty() {
                let next_idx = self.next_meaningful(line_idx + 1, end);
                if next_idx < end && self.lines[next_idx].indent > expected_indent {
                    let child = &self.lines[next_idx];
                    if child.code == "-" || child.code.starts_with("- ") {
                        let mut sub_cur = next_idx;
                        let sub_arr =
                            self.parse_sequence(&mut sub_cur, end, child.indent, depth + 1)?;
                        *cursor = sub_cur;
                        Value::Array(sub_arr)
                    } else if split_key_value(child.code).is_some() {
                        let mut sub_cur = next_idx;
                        let sub_map =
                            self.parse_mapping(&mut sub_cur, end, child.indent, depth + 1)?;
                        *cursor = sub_cur;
                        Value::Object(sub_map)
                    } else {
                        let v = self.parse_inline_value(
                            child.code,
                            child.line_no,
                            child.code_col,
                            depth + 1,
                        )?;
                        *cursor = next_idx + 1;
                        v
                    }
                } else {
                    *cursor = line_idx + 1;
                    Value::Null
                }
            } else if let Some(chomp) = parse_block_scalar_header(after_dash) {
                let (s, next_cursor) =
                    self.parse_block_scalar(line_idx + 1, end, expected_indent, chomp, line_no)?;
                *cursor = next_cursor;
                Value::String(s)
            } else if after_dash == "-" || after_dash.starts_with("- ") {
                let mut sub_items = Vec::new();
                let first_sub_val = self.parse_inline_value(
                    after_dash[1..].trim(),
                    line_no,
                    dash_offset + 2,
                    depth + 1,
                )?;
                sub_items.push(first_sub_val);
                let mut sub_cur = line_idx + 1;
                let sub_next = self.next_meaningful(sub_cur, end);
                if sub_next < end
                    && self.lines[sub_next].indent == dash_offset
                    && (self.lines[sub_next].code == "-"
                        || self.lines[sub_next].code.starts_with("- "))
                {
                    sub_cur = sub_next;
                    let tail = self.parse_sequence(&mut sub_cur, end, dash_offset, depth + 1)?;
                    sub_items.extend(tail);
                }
                *cursor = sub_cur;
                Value::Array(sub_items)
            } else if split_key_value(after_dash).is_some() {
                let (first_val_map, next_cur) = self.parse_sequence_item_map(
                    line_idx,
                    after_dash,
                    dash_offset,
                    expected_indent,
                    end,
                    depth + 1,
                )?;
                *cursor = next_cur;
                Value::Object(first_val_map)
            } else if starts_unclosed_flow(after_dash) {
                let (v, end_flow_idx) = self.parse_multiline_flow(line_idx, end, depth + 1)?;
                *cursor = end_flow_idx + 1;
                v
            } else {
                let v = self.parse_inline_value(after_dash, line_no, dash_offset + 1, depth + 1)?;
                *cursor = line_idx + 1;
                v
            };

            arr.push(val);
        }

        Ok(arr)
    }

    fn parse_sequence_item_map(
        &mut self,
        first_line_idx: usize,
        first_code: &str,
        item_indent: usize,
        seq_indent: usize,
        end: usize,
        depth: usize,
    ) -> Result<(Map<String, Value>, usize), YamlError> {
        let mut map = Map::new();
        let mut deferred_merges: Vec<Value> = Vec::new();
        let first_line_no = self.lines[first_line_idx].line_no;
        let (raw_k, raw_v) = split_key_value(first_code).unwrap();
        let key = unquote_scalar(raw_k, first_line_no, item_indent + 1, self.src)?;
        let (anchor_opt, val_rest) = strip_anchor_prefix(raw_v);

        let mut cursor;
        let first_val = if let Some(chomp) = parse_block_scalar_header(val_rest) {
            let (s, next_cursor) = self.parse_block_scalar(
                first_line_idx + 1,
                end,
                item_indent,
                chomp,
                first_line_no,
            )?;
            cursor = next_cursor;
            Value::String(s)
        } else if !val_rest.is_empty() {
            if starts_unclosed_flow(val_rest) {
                let (v, end_flow_idx) =
                    self.parse_multiline_flow(first_line_idx, end, depth + 1)?;
                cursor = end_flow_idx + 1;
                v
            } else {
                let v = self.parse_inline_value(
                    val_rest,
                    first_line_no,
                    item_indent + raw_k.len() + 2,
                    depth + 1,
                )?;
                cursor = first_line_idx + 1;
                v
            }
        } else {
            let next_idx = self.next_meaningful(first_line_idx + 1, end);
            if next_idx < end && self.lines[next_idx].indent > item_indent {
                let child = &self.lines[next_idx];
                if child.code == "-" || child.code.starts_with("- ") {
                    let mut sub_cur = next_idx;
                    let sub_arr =
                        self.parse_sequence(&mut sub_cur, end, child.indent, depth + 1)?;
                    cursor = sub_cur;
                    Value::Array(sub_arr)
                } else if split_key_value(child.code).is_some() {
                    let mut sub_cur = next_idx;
                    let sub_map = self.parse_mapping(&mut sub_cur, end, child.indent, depth + 1)?;
                    cursor = sub_cur;
                    Value::Object(sub_map)
                } else {
                    let v = self.parse_inline_value(
                        child.code,
                        child.line_no,
                        child.code_col,
                        depth + 1,
                    )?;
                    cursor = next_idx + 1;
                    v
                }
            } else if next_idx < end
                && self.lines[next_idx].indent == item_indent
                && (self.lines[next_idx].code == "-" || self.lines[next_idx].code.starts_with("- "))
            {
                let mut sub_cur = next_idx;
                let sub_arr = self.parse_sequence(&mut sub_cur, end, item_indent, depth + 1)?;
                cursor = sub_cur;
                Value::Array(sub_arr)
            } else {
                cursor = first_line_idx + 1;
                Value::Null
            }
        };

        if let Some(anchor) = anchor_opt {
            self.anchors.insert(anchor.to_string(), first_val.clone());
        }
        if key == "<<" {
            deferred_merges.push(first_val);
        } else {
            map.insert(key, first_val);
        }

        let next_idx = self.next_meaningful(cursor, end);
        if next_idx < end {
            let next_line = &self.lines[next_idx];
            if next_line.indent > seq_indent
                && !(next_line.indent == seq_indent
                    && (next_line.code == "-" || next_line.code.starts_with("- ")))
            {
                if next_line.indent != item_indent {
                    return Err(self.err(
                        next_line.line_no,
                        next_line.code_col,
                        format!(
                            "unexpected indentation inside sequence item (expected {}, found {})",
                            item_indent, next_line.indent
                        ),
                    ));
                }
                let mut rest_cur = next_idx;
                let rest_map = self.parse_mapping(&mut rest_cur, end, item_indent, depth)?;
                for (rk, rv) in rest_map {
                    map.insert(rk, rv);
                }
                cursor = rest_cur;
            }
        }

        for merge_val in deferred_merges {
            apply_yaml_merge(&mut map, &merge_val);
        }
        Ok((map, cursor))
    }

    fn parse_block_scalar(
        &self,
        start_idx: usize,
        end: usize,
        parent_indent: usize,
        (folded, chomp, explicit_indent): (bool, ChompMode, Option<usize>),
        header_line: usize,
    ) -> Result<(String, usize), YamlError> {
        let mut cursor = start_idx;
        let mut content_indent = explicit_indent.map(|n| parent_indent + n);

        if content_indent.is_none() {
            let mut probe = cursor;
            while probe < end {
                let l = &self.lines[probe];
                if l.raw.trim().is_empty() {
                    probe += 1;
                    continue;
                }
                if l.indent > parent_indent {
                    content_indent = Some(l.indent);
                }
                break;
            }
        }

        let Some(base_indent) = content_indent else {
            while cursor < end && self.lines[cursor].raw.trim().is_empty() {
                cursor += 1;
            }
            return Ok((String::new(), cursor));
        };

        if base_indent <= parent_indent {
            return Err(self.err(header_line, 1, "invalid explicit block scalar indentation"));
        }

        let mut collected: Vec<String> = Vec::new();
        let mut trailing_blanks = 0usize;

        while cursor < end {
            let l = &self.lines[cursor];
            if l.raw.trim().is_empty() {
                trailing_blanks += 1;
                collected.push(String::new());
                cursor += 1;
                continue;
            }
            if l.indent < base_indent {
                break;
            }
            trailing_blanks = 0;
            let text = if l.raw.len() >= base_indent {
                &l.raw[base_indent..]
            } else {
                ""
            };
            collected.push(text.to_string());
            cursor += 1;
        }

        while collected.last().is_some_and(String::is_empty) {
            collected.pop();
        }

        let mut out = if folded {
            fold_block_lines(&collected)
        } else {
            collected.join("\n")
        };

        match chomp {
            ChompMode::Strip => {}
            ChompMode::Clip => {
                if !out.is_empty() {
                    out.push('\n');
                }
            }
            ChompMode::Keep => {
                if !out.is_empty() {
                    out.push('\n');
                }
                for _ in 0..trailing_blanks {
                    out.push('\n');
                }
            }
        }
        Ok((out, cursor))
    }

    fn parse_multiline_flow(
        &mut self,
        start_idx: usize,
        end: usize,
        depth: usize,
    ) -> Result<(Value, usize), YamlError> {
        let first = &self.lines[start_idx];
        let first_frag = if let Some((_, rhs)) = split_key_value(first.code) {
            rhs.trim()
        } else if let Some(rest) = first.code.strip_prefix('-') {
            rest.trim()
        } else {
            first.code
        };
        let mut buf = first_frag.to_string();
        let mut cur = start_idx;
        let mut balance = flow_bracket_balance(&buf);

        while balance > 0 && cur + 1 < end {
            cur += 1;
            if self.lines[cur].is_blank_or_comment {
                continue;
            }
            buf.push(' ');
            buf.push_str(self.lines[cur].code);
            balance = flow_bracket_balance(&buf);
        }

        if balance != 0 {
            return Err(self.err(
                first.line_no,
                first.code_col,
                "unclosed flow collection ('{' or '[')",
            ));
        }
        let val = self.parse_inline_value(&buf, first.line_no, first.code_col, depth)?;
        Ok((val, cur))
    }

    fn parse_inline_value(
        &mut self,
        raw: &str,
        line_no: usize,
        col: usize,
        depth: usize,
    ) -> Result<Value, YamlError> {
        if depth >= MAX_YAML_DEPTH {
            return Err(self.err(line_no, col, "maximum YAML nesting depth exceeded"));
        }
        let (anchor_opt, s) = strip_anchor_prefix(raw.trim());
        if s.is_empty() {
            let v = Value::Null;
            if let Some(a) = anchor_opt {
                self.anchors.insert(a.to_string(), v.clone());
            }
            return Ok(v);
        }

        let val = if let Some(alias) = s.strip_prefix('*') {
            let name = alias.trim();
            self.alias_expansions += 1;
            if self.alias_expansions > MAX_ALIAS_EXPANSIONS {
                return Err(self.err(line_no, col, "too many YAML alias expansions"));
            }
            self.anchors
                .get(name)
                .cloned()
                .ok_or_else(|| self.err(line_no, col, format!("undefined YAML alias '*{name}'")))?
        } else if s.starts_with('{') {
            let inner = s
                .strip_prefix('{')
                .and_then(|r| r.strip_suffix('}'))
                .ok_or_else(|| self.err(line_no, col, "unclosed flow mapping '{'"))?;
            let mut map = Map::new();
            let mut deferred_merges: Vec<Value> = Vec::new();
            for part in split_top_level_flow(inner, ',') {
                let part = part.trim();
                if part.is_empty() {
                    continue;
                }
                let Some((k, v)) = split_key_value(part) else {
                    return Err(self.err(
                        line_no,
                        col,
                        format!("invalid entry '{part}' inside flow mapping"),
                    ));
                };
                let key = unquote_scalar(k, line_no, col, self.src)?;
                let parsed_v = if v.is_empty() {
                    Value::Null
                } else {
                    self.parse_inline_value(v, line_no, col, depth + 1)?
                };
                if key == "<<" {
                    deferred_merges.push(parsed_v);
                } else {
                    map.insert(key, parsed_v);
                }
            }
            for merge_val in deferred_merges {
                apply_yaml_merge(&mut map, &merge_val);
            }
            Value::Object(map)
        } else if s.starts_with('[') {
            let inner = s
                .strip_prefix('[')
                .and_then(|r| r.strip_suffix(']'))
                .ok_or_else(|| self.err(line_no, col, "unclosed flow sequence '['"))?;
            let mut arr = Vec::new();
            for part in split_top_level_flow(inner, ',') {
                let part = part.trim();
                if part.is_empty() {
                    continue;
                }
                arr.push(self.parse_inline_value(part, line_no, col, depth + 1)?);
            }
            Value::Array(arr)
        } else {
            parse_scalar(s, line_no, col, self.src)?
        };

        if let Some(name) = anchor_opt {
            self.anchors.insert(name.to_string(), val.clone());
        }
        Ok(val)
    }
}

fn fold_block_lines(lines: &[String]) -> String {
    let mut out = String::new();
    for (idx, line) in lines.iter().enumerate() {
        if idx == 0 {
            out.push_str(line);
            continue;
        }
        let prev_empty = lines[idx - 1].is_empty();
        if line.is_empty() {
            out.push('\n');
        } else if prev_empty {
            out.push_str(line);
        } else {
            out.push(' ');
            out.push_str(line);
        }
    }
    out
}

fn parse_block_scalar_header(s: &str) -> Option<(bool, ChompMode, Option<usize>)> {
    let t = s.trim();
    let first = t.chars().next()?;
    let folded = match first {
        '|' => false,
        '>' => true,
        _ => return None,
    };
    let rest = &t[1..];
    if rest.len() > 2 {
        return None;
    }
    let mut chomp = ChompMode::Clip;
    let mut indent: Option<usize> = None;
    for ch in rest.chars() {
        match ch {
            '-' => chomp = ChompMode::Strip,
            '+' => chomp = ChompMode::Keep,
            '1'..='9' => indent = Some((ch as u8 - b'0') as usize),
            _ => return None,
        }
    }
    Some((folded, chomp, indent))
}

fn starts_unclosed_flow(s: &str) -> bool {
    let trimmed = s.trim();
    (trimmed.starts_with('{') || trimmed.starts_with('[')) && flow_bracket_balance(trimmed) > 0
}

fn flow_bracket_balance(s: &str) -> i32 {
    let mut depth = 0i32;
    let mut in_single = false;
    let mut in_double = false;
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let ch = bytes[i] as char;
        if ch == '\\' && in_double {
            i += 2;
            continue;
        }
        if ch == '\'' && !in_double {
            if in_single && i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                i += 2;
                continue;
            }
            in_single = !in_single;
        } else if ch == '"' && !in_single {
            in_double = !in_double;
        } else if !in_single && !in_double {
            match ch {
                '{' | '[' => depth += 1,
                '}' | ']' => depth -= 1,
                _ => {}
            }
        }
        i += 1;
    }
    depth
}

fn split_top_level_flow(s: &str, sep: char) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth_brace = 0i32;
    let mut depth_bracket = 0i32;
    let mut in_single = false;
    let mut in_double = false;
    let mut start = 0usize;
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let ch = bytes[i] as char;
        if ch == '\\' && in_double {
            i += 2;
            continue;
        }
        if ch == '\'' && !in_double {
            if in_single && i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                i += 2;
                continue;
            }
            in_single = !in_single;
        } else if ch == '"' && !in_single {
            in_double = !in_double;
        } else if !in_single && !in_double {
            match ch {
                '{' => depth_brace += 1,
                '}' => depth_brace -= 1,
                '[' => depth_bracket += 1,
                ']' => depth_bracket -= 1,
                c if c == sep && depth_brace == 0 && depth_bracket == 0 => {
                    parts.push(&s[start..i]);
                    start = i + 1;
                }
                _ => {}
            }
        }
        i += 1;
    }
    parts.push(&s[start..]);
    parts
}

fn split_key_value(s: &str) -> Option<(&str, &str)> {
    let bytes = s.as_bytes();
    let mut in_single = false;
    let mut in_double = false;
    let mut depth_brace = 0i32;
    let mut depth_bracket = 0i32;
    let mut i = 0usize;
    while i < bytes.len() {
        let ch = bytes[i] as char;
        if ch == '\\' && in_double {
            i += 2;
            continue;
        }
        if ch == '\'' && !in_double {
            if in_single && i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                i += 2;
                continue;
            }
            in_single = !in_single;
        } else if ch == '"' && !in_single {
            in_double = !in_double;
        } else if !in_single && !in_double {
            match ch {
                '{' => depth_brace += 1,
                '}' => depth_brace -= 1,
                '[' => depth_bracket += 1,
                ']' => depth_bracket -= 1,
                ':' if depth_brace == 0 && depth_bracket == 0 => {
                    let next_ok = i + 1 == bytes.len()
                        || bytes[i + 1].is_ascii_whitespace()
                        || (i > 0 && matches!(bytes[i - 1], b'"' | b'\''));
                    if next_ok {
                        return Some((s[..i].trim(), s[i + 1..].trim()));
                    }
                }
                _ => {}
            }
        }
        i += 1;
    }
    None
}

fn strip_anchor_prefix(raw: &str) -> (Option<&str>, &str) {
    let s = raw.trim();
    if let Some(after) = s.strip_prefix('&') {
        if let Some((name, rest)) = after.split_once(char::is_whitespace) {
            if !name.is_empty() {
                return (Some(name), rest.trim_start());
            }
        } else if !after.is_empty() {
            return (Some(after), "");
        }
    }
    (None, s)
}

fn apply_yaml_merge(target: &mut Map<String, Value>, merge_val: &Value) {
    match merge_val {
        Value::Object(src) => {
            for (k, v) in src {
                target.entry(k.clone()).or_insert_with(|| v.clone());
            }
        }
        Value::Array(items) => {
            for item in items {
                apply_yaml_merge(target, item);
            }
        }
        _ => {}
    }
}

fn unquote_scalar(raw: &str, line_no: usize, col: usize, src: &str) -> Result<String, YamlError> {
    let s = raw.trim();
    if s.starts_with('"') {
        if s.len() < 2 || !s.ends_with('"') {
            return Err(build_error(
                src,
                line_no,
                col,
                "unclosed double-quoted string",
            ));
        }
        return unescape_double_quoted(&s[1..s.len() - 1], line_no, col, src);
    }
    if s.starts_with('\'') {
        if s.len() < 2 || !s.ends_with('\'') {
            return Err(build_error(
                src,
                line_no,
                col,
                "unclosed single-quoted string",
            ));
        }
        return Ok(s[1..s.len() - 1].replace("''", "'"));
    }
    Ok(s.to_string())
}

fn unescape_double_quoted(
    inner: &str,
    line_no: usize,
    col: usize,
    src: &str,
) -> Result<String, YamlError> {
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let Some(esc) = chars.next() else {
            return Err(build_error(
                src,
                line_no,
                col,
                "trailing backslash in double-quoted string",
            ));
        };
        match esc {
            '0' => out.push('\0'),
            'a' => out.push('\x07'),
            'b' => out.push('\x08'),
            't' => out.push('\t'),
            'n' => out.push('\n'),
            'v' => out.push('\x0b'),
            'f' => out.push('\x0c'),
            'r' => out.push('\r'),
            'e' => out.push('\x1b'),
            ' ' => out.push(' '),
            '"' => out.push('"'),
            '/' => out.push('/'),
            '\\' => out.push('\\'),
            'N' => out.push('\u{0085}'),
            '_' => out.push('\u{00A0}'),
            'x' => {
                let hex: String = chars.by_ref().take(2).collect();
                let cp = u32::from_str_radix(&hex, 16)
                    .ok()
                    .and_then(char::from_u32)
                    .ok_or_else(|| build_error(src, line_no, col, "invalid \\x escape"))?;
                out.push(cp);
            }
            'u' => {
                let hex: String = chars.by_ref().take(4).collect();
                let cp = u32::from_str_radix(&hex, 16)
                    .ok()
                    .and_then(char::from_u32)
                    .ok_or_else(|| build_error(src, line_no, col, "invalid \\u escape"))?;
                out.push(cp);
            }
            'U' => {
                let hex: String = chars.by_ref().take(8).collect();
                let cp = u32::from_str_radix(&hex, 16)
                    .ok()
                    .and_then(char::from_u32)
                    .ok_or_else(|| build_error(src, line_no, col, "invalid \\U escape"))?;
                out.push(cp);
            }
            other => {
                return Err(build_error(
                    src,
                    line_no,
                    col,
                    format!("unsupported escape sequence '\\{other}'"),
                ));
            }
        }
    }
    Ok(out)
}

fn parse_scalar(raw: &str, line_no: usize, col: usize, src: &str) -> Result<Value, YamlError> {
    let s = raw.trim();
    if s.starts_with('"') || s.starts_with('\'') {
        return Ok(Value::String(unquote_scalar(s, line_no, col, src)?));
    }

    match s {
        "null" | "Null" | "NULL" | "~" => return Ok(Value::Null),
        "true" | "True" | "TRUE" => return Ok(Value::Bool(true)),
        "false" | "False" | "FALSE" => return Ok(Value::Bool(false)),
        _ => {}
    }

    if let Some(hex) = s.strip_prefix("0x")
        && !hex.is_empty()
        && let Ok(n) = i64::from_str_radix(hex, 16)
    {
        return Ok(Value::Number(n.into()));
    }
    if let Some(oct) = s.strip_prefix("0o")
        && !oct.is_empty()
        && let Ok(n) = i64::from_str_radix(oct, 8)
    {
        return Ok(Value::Number(n.into()));
    }

    let unsigned = s.strip_prefix(['+', '-']).unwrap_or(s);
    let leading_zero_multi = unsigned.len() > 1
        && unsigned.starts_with('0')
        && unsigned.bytes().all(|b| b.is_ascii_digit());

    if !leading_zero_multi {
        if let Ok(n) = s.parse::<i64>() {
            return Ok(Value::Number(n.into()));
        }
        if let Ok(n) = s.parse::<u64>() {
            return Ok(Value::Number(n.into()));
        }
        if (s.contains('.') || s.contains('e') || s.contains('E'))
            && s.bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'+' | b'-' | b'e' | b'E'))
            && let Ok(f) = s.parse::<f64>()
            && f.is_finite()
            && let Some(num) = Number::from_f64(f)
        {
            return Ok(Value::Number(num));
        }
    }

    Ok(Value::String(s.to_string()))
}

// ============================================================================
// Canonical YAML 1.2 Emitter (with canonical top-level section ordering)
// ============================================================================

const CANONICAL_TOP_ORDER: &[&str] = &[
    "schema",
    "meta",
    "log",
    "api",
    "state",
    "profiles",
    "sources",
    "listeners",
    "upstreams",
    "dns",
    "routing",
    "system",
    "router",
    "devices",
    "policies",
    "panel",
    "telegram",
    "desktop",
];

pub fn to_yaml_string(val: &Value) -> String {
    let mut out = String::new();
    match val {
        Value::Object(map) => {
            if map.is_empty() {
                out.push_str("{}\n");
            } else {
                let mut ordered_keys: Vec<&String> = Vec::with_capacity(map.len());
                for &k in CANONICAL_TOP_ORDER {
                    if let Some((key_ref, _)) = map.get_key_value(k) {
                        ordered_keys.push(key_ref);
                    }
                }
                for k in map.keys() {
                    if !CANONICAL_TOP_ORDER.contains(&k.as_str()) {
                        ordered_keys.push(k);
                    }
                }
                for (idx, k) in ordered_keys.iter().enumerate() {
                    if idx > 0 {
                        out.push('\n');
                    }
                    emit_kv(k, &map[*k], 0, &mut out);
                }
            }
        }
        Value::Array(arr) => {
            if arr.is_empty() {
                out.push_str("[]\n");
            } else {
                emit_seq(arr, 0, &mut out);
            }
        }
        scalar => {
            emit_scalar(scalar, 0, &mut out);
        }
    }
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

fn is_plain_safe_key(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        && !matches!(
            s,
            "true" | "True" | "TRUE" | "false" | "False" | "FALSE" | "null" | "Null" | "NULL" | "~"
        )
        && s.parse::<i64>().is_err()
}

fn needs_quotes(s: &str) -> bool {
    if s.is_empty() {
        return true;
    }
    if s.starts_with(char::is_whitespace) || s.ends_with(char::is_whitespace) {
        return true;
    }
    if matches!(
        s,
        "true"
            | "True"
            | "TRUE"
            | "false"
            | "False"
            | "FALSE"
            | "yes"
            | "no"
            | "on"
            | "off"
            | "null"
            | "Null"
            | "NULL"
            | "~"
    ) {
        return true;
    }
    let first = s.as_bytes()[0];
    if matches!(
        first,
        b'-' | b'?'
            | b':'
            | b'['
            | b']'
            | b'{'
            | b'}'
            | b','
            | b'&'
            | b'*'
            | b'#'
            | b'!'
            | b'|'
            | b'>'
            | b'\''
            | b'"'
            | b'%'
            | b'@'
            | b'`'
    ) {
        return true;
    }
    // Flow indicators anywhere would break a compact flow sequence (`[a, b]`),
    // e.g. a DSL rule `domain:a.com,b.com -> server` emitted inside `[...]`.
    if s.contains([',', '[', ']', '{', '}']) {
        return true;
    }
    if s.contains(": ") || s.ends_with(':') || s.contains(" #") {
        return true;
    }
    if s.chars().any(|c| c.is_control()) {
        return true;
    }
    let unsigned = s.strip_prefix(['+', '-']).unwrap_or(s);
    !unsigned.is_empty()
        && unsigned.bytes().all(|b| {
            b.is_ascii_digit() || matches!(b, b'.' | b'+' | b'-' | b'e' | b'E' | b'x' | b'o')
        })
        && (s.parse::<i64>().is_ok()
            || s.parse::<u64>().is_ok()
            || s.parse::<f64>().is_ok()
            || s.starts_with("0x")
            || s.starts_with("0o")
            || (unsigned.len() > 1 && unsigned.starts_with('0')))
}

fn format_quoted_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 4);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\0' => out.push_str("\\0"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn format_key(k: &str) -> String {
    if is_plain_safe_key(k) {
        k.to_string()
    } else {
        format_quoted_string(k)
    }
}

fn format_inline_scalar(val: &Value) -> Option<String> {
    match val {
        Value::Null => Some("null".to_string()),
        Value::Bool(true) => Some("true".to_string()),
        Value::Bool(false) => Some("false".to_string()),
        Value::Number(n) => Some(n.to_string()),
        Value::String(s) => {
            if s.contains('\r')
                || s.chars()
                    .any(|c| (c as u32) < 0x20 && c != '\n' && c != '\t')
                || s == "\n"
                || s.ends_with("\n\n")
            {
                Some(format_quoted_string(s))
            } else if s.contains('\n') {
                None
            } else if needs_quotes(s) {
                Some(format_quoted_string(s))
            } else {
                Some(s.clone())
            }
        }
        Value::Array(arr) if arr.is_empty() => Some("[]".to_string()),
        Value::Object(map) if map.is_empty() => Some("{}".to_string()),
        _ => None,
    }
}

fn try_format_compact_seq(arr: &[Value]) -> Option<String> {
    if arr.is_empty() {
        return Some("[]".to_string());
    }
    if arr.len() > 6 {
        return None;
    }
    let mut parts = Vec::with_capacity(arr.len());
    let mut total = 2usize;
    for item in arr {
        if item.is_object() || item.is_array() {
            return None;
        }
        let s = format_inline_scalar(item)?;
        total += s.len() + 2;
        if total > 72 {
            return None;
        }
        parts.push(s);
    }
    Some(format!("[{}]", parts.join(", ")))
}

fn emit_scalar(val: &Value, indent: usize, out: &mut String) {
    if let Some(inline) = format_inline_scalar(val) {
        out.push_str(&inline);
        return;
    }
    if let Value::String(s) = val {
        let chomp = if s.ends_with('\n') { "|" } else { "|-" };
        out.push_str(chomp);
        let pad = " ".repeat(indent + 2);
        let trimmed = s.strip_suffix('\n').unwrap_or(s.as_str());
        for line in trimmed.split('\n') {
            out.push('\n');
            if !line.is_empty() {
                out.push_str(&pad);
                out.push_str(line);
            }
        }
    }
}

fn emit_kv(k: &str, v: &Value, indent: usize, out: &mut String) {
    let pad = " ".repeat(indent);
    out.push_str(&pad);
    out.push_str(&format_key(k));
    out.push(':');
    match v {
        Value::Object(sub) if !sub.is_empty() => {
            out.push('\n');
            emit_map(sub, indent + 2, out);
        }
        Value::Array(arr) if !arr.is_empty() => {
            if let Some(compact) = try_format_compact_seq(arr) {
                out.push(' ');
                out.push_str(&compact);
            } else {
                out.push('\n');
                emit_seq(arr, indent + 2, out);
            }
        }
        _ => {
            out.push(' ');
            emit_scalar(v, indent, out);
        }
    }
}

fn emit_map(map: &Map<String, Value>, indent: usize, out: &mut String) {
    for (idx, (k, v)) in map.iter().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        emit_kv(k, v, indent, out);
    }
}

fn emit_seq(arr: &[Value], indent: usize, out: &mut String) {
    let pad = " ".repeat(indent);
    for (idx, item) in arr.iter().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        out.push_str(&pad);
        out.push('-');
        match item {
            Value::Object(sub) if !sub.is_empty() => {
                let mut iter = sub.iter();
                if let Some((first_k, first_v)) = iter.next() {
                    out.push(' ');
                    out.push_str(&format_key(first_k));
                    out.push(':');
                    match first_v {
                        Value::Object(nested) if !nested.is_empty() => {
                            out.push('\n');
                            emit_map(nested, indent + 4, out);
                        }
                        Value::Array(nested) if !nested.is_empty() => {
                            if let Some(compact) = try_format_compact_seq(nested) {
                                out.push(' ');
                                out.push_str(&compact);
                            } else {
                                out.push('\n');
                                emit_seq(nested, indent + 4, out);
                            }
                        }
                        _ => {
                            out.push(' ');
                            emit_scalar(first_v, indent + 2, out);
                        }
                    }
                    let rest: Map<String, Value> =
                        iter.map(|(k, v)| (k.clone(), v.clone())).collect();
                    if !rest.is_empty() {
                        out.push('\n');
                        emit_map(&rest, indent + 2, out);
                    }
                }
            }
            Value::Array(sub) if !sub.is_empty() => {
                if let Some(compact) = try_format_compact_seq(sub) {
                    out.push(' ');
                    out.push_str(&compact);
                } else {
                    out.push('\n');
                    emit_seq(sub, indent + 2, out);
                }
            }
            _ => {
                out.push(' ');
                emit_scalar(item, indent, out);
            }
        }
    }
}

// ============================================================================
// Comment-Preserving CST Patcher
// ============================================================================

#[derive(Debug, Clone)]
struct MappingEntrySpan {
    key: String,
    entry_start: usize,
    entry_end: usize,
}

fn find_mapping_entries_at_indent(
    src: &str,
    range_start: usize,
    range_end: usize,
    expected_indent: usize,
) -> Option<(usize, Vec<MappingEntrySpan>)> {
    let slice = &src[range_start..range_end];
    let lines = scan_lines(slice).ok()?;
    let mut entries = Vec::new();
    let mut pending_leading_start: Option<usize> = None;
    let mut doc_preamble_end: Option<usize> = None;

    for l in &lines {
        let abs_start = range_start + l.byte_start;
        if l.is_blank_or_comment {
            if l.indent == 0 && (l.code == "---" || l.code == "...") {
                continue;
            }
            if pending_leading_start.is_none() {
                pending_leading_start = Some(abs_start);
            }
            continue;
        }
        if l.indent == 0 && (l.code == "---" || l.code.starts_with("--- ")) {
            continue;
        }
        if l.indent == 0 && l.code == "..." {
            break;
        }
        if l.indent < expected_indent {
            return None;
        }
        if l.indent == expected_indent {
            if l.code == "-" || l.code.starts_with("- ") {
                return None;
            }
            let (raw_k, _) = split_key_value(l.code)?;
            let key = unquote_scalar(raw_k, l.line_no, l.code_col, slice).ok()?;
            if doc_preamble_end.is_none() {
                doc_preamble_end = Some(abs_start);
            }
            if let Some(prev) = entries.last_mut() {
                let prev_entry: &mut MappingEntrySpan = prev;
                prev_entry.entry_end = pending_leading_start.unwrap_or(abs_start);
            }
            entries.push(MappingEntrySpan {
                key,
                entry_start: abs_start,
                entry_end: range_end,
            });
            pending_leading_start = None;
        } else {
            pending_leading_start = None;
        }
    }

    if let Some(last) = entries.last_mut() {
        last.entry_end = pending_leading_start.unwrap_or(range_end);
    }
    Some((doc_preamble_end.unwrap_or(range_end), entries))
}

fn emit_single_entry(key: &str, val: &Value, indent: usize) -> String {
    let mut out = String::new();
    emit_kv(key, val, indent, &mut out);
    out.push('\n');
    out
}

#[allow(clippy::too_many_arguments)]
fn patch_mapping_region(
    src: &str,
    range_start: usize,
    range_end: usize,
    indent: usize,
    existing_map: &Map<String, Value>,
    target_map: &Map<String, Value>,
    preserve_unmentioned: bool,
    preserve_x_extensions: bool,
) -> Option<String> {
    let (preamble_end, entries) =
        find_mapping_entries_at_indent(src, range_start, range_end, indent)?;
    if entries.is_empty() {
        return None;
    }

    let mut out = String::with_capacity(range_end - range_start + 128);
    let first_entry_start = entries[0].entry_start;
    if range_start < first_entry_start {
        out.push_str(&src[range_start..first_entry_start]);
    } else if range_start < preamble_end {
        out.push_str(&src[range_start..preamble_end]);
    }

    let mut seen = HashSet::new();

    for (idx, entry) in entries.iter().enumerate() {
        if idx > 0 {
            let prev_end = entries[idx - 1].entry_end;
            if prev_end < entry.entry_start {
                out.push_str(&src[prev_end..entry.entry_start]);
            }
        }
        seen.insert(entry.key.clone());

        let old_val = existing_map.get(&entry.key);
        let new_val = target_map.get(&entry.key);

        match new_val {
            Some(nv) => {
                if old_val == Some(nv) {
                    out.push_str(&src[entry.entry_start..entry.entry_end]);
                    if !out.ends_with('\n') && entry.entry_end < range_end {
                        out.push('\n');
                    }
                } else if let (Some(Value::Object(old_sub)), Value::Object(new_sub)) = (old_val, nv)
                    && !old_sub.is_empty()
                    && !new_sub.is_empty()
                    && let Some(patched_sub) = patch_nested_entry_value(
                        src,
                        entry.entry_start,
                        entry.entry_end,
                        indent,
                        old_sub,
                        new_sub,
                        preserve_x_extensions,
                    )
                {
                    out.push_str(&patched_sub);
                } else {
                    out.push_str(&emit_single_entry(&entry.key, nv, indent));
                }
            }
            None => {
                let keep =
                    preserve_unmentioned || (preserve_x_extensions && entry.key.starts_with("x-"));
                if keep {
                    out.push_str(&src[entry.entry_start..entry.entry_end]);
                    if !out.ends_with('\n') && entry.entry_end < range_end {
                        out.push('\n');
                    }
                }
            }
        }
    }

    let last_end = entries.last().map_or(range_end, |e| e.entry_end);
    let epilogue = if last_end < range_end {
        &src[last_end..range_end]
    } else {
        ""
    };

    let mut ordered_new_keys: Vec<&String> = Vec::new();
    if indent == 0 {
        for &ck in CANONICAL_TOP_ORDER {
            if !seen.contains(ck)
                && let Some((key_ref, _)) = target_map.get_key_value(ck)
            {
                ordered_new_keys.push(key_ref);
            }
        }
    }
    for k in target_map.keys() {
        if !seen.contains(k) && !ordered_new_keys.contains(&k) {
            ordered_new_keys.push(k);
        }
    }

    let mut added_any = false;
    for k in ordered_new_keys {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        if indent == 0 && !out.ends_with("\n\n") && !added_any {
            out.push('\n');
        }
        added_any = true;
        out.push_str(&emit_single_entry(k, &target_map[k], indent));
    }

    if !epilogue.is_empty() {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(epilogue);
    }

    Some(out)
}

fn patch_nested_entry_value(
    src: &str,
    entry_start: usize,
    entry_end: usize,
    parent_indent: usize,
    old_sub: &Map<String, Value>,
    new_sub: &Map<String, Value>,
    preserve_x_extensions: bool,
) -> Option<String> {
    let header_nl = src[entry_start..entry_end].find('\n')?;
    let body_start = entry_start + header_nl + 1;
    let header_line = &src[entry_start..body_start];
    let code_part = strip_comment_outside_quotes(header_line.trim_end());
    if !code_part.ends_with(':') {
        return None;
    }

    let sub_lines = scan_lines(&src[body_start..entry_end]).ok()?;
    let child_indent = sub_lines
        .iter()
        .find(|l| !l.is_blank_or_comment)
        .map(|l| l.indent)?;
    if child_indent <= parent_indent {
        return None;
    }

    let patched_body = patch_mapping_region(
        src,
        body_start,
        entry_end,
        child_indent,
        old_sub,
        new_sub,
        false,
        preserve_x_extensions,
    )?;

    let mut combined = String::with_capacity(header_line.len() + patched_body.len());
    combined.push_str(header_line);
    combined.push_str(&patched_body);
    Some(combined)
}

pub fn patch_yaml_document(
    original: &str,
    new_root: &Map<String, Value>,
    preserve_x_extensions: bool,
) -> Result<String, YamlError> {
    if original.trim().is_empty() {
        return Ok(to_yaml_string(&Value::Object(new_root.clone())));
    }
    let existing = parse_yaml(original)?;
    let Some(existing_map) = existing.as_object() else {
        return Ok(to_yaml_string(&Value::Object(new_root.clone())));
    };

    if existing_map == new_root {
        return Ok(original.to_string());
    }

    let Some(patched) = patch_mapping_region(
        original,
        0,
        original.len(),
        0,
        existing_map,
        new_root,
        false,
        preserve_x_extensions,
    ) else {
        return Ok(to_yaml_string(&Value::Object(new_root.clone())));
    };

    let mut expected = new_root.clone();
    if preserve_x_extensions {
        for (k, v) in existing_map {
            if k.starts_with("x-") && !expected.contains_key(k) {
                expected.insert(k.clone(), v.clone());
            }
        }
    }

    if parse_yaml(&patched)
        .ok()
        .and_then(|v| v.as_object().cloned())
        == Some(expected.clone())
    {
        Ok(patched)
    } else {
        Ok(to_yaml_string(&Value::Object(expected)))
    }
}

pub fn patch_yaml_sections(
    original: &str,
    updates: &Map<String, Value>,
    removals: &[&str],
) -> Result<String, YamlError> {
    if original.trim().is_empty() {
        let mut map = updates.clone();
        for rem in removals {
            map.remove(*rem);
        }
        return Ok(to_yaml_string(&Value::Object(map)));
    }
    let existing = parse_yaml(original)?;
    let mut target = existing.as_object().cloned().unwrap_or_default();
    for rem in removals {
        target.remove(*rem);
    }
    for (k, v) in updates {
        target.insert(k.clone(), v.clone());
    }
    patch_yaml_document(original, &target, true)
}

// ============================================================================
// Tachyon Config v1 Helpers (Migration & Control/Data Plane Split)
// ============================================================================

pub fn is_control_plane_key(key: &str) -> bool {
    CONTROL_PLANE_TOP_KEYS.contains(&key) || key.starts_with("x-")
}

/// Parse either JSON or YAML config text into a `serde_json::Value`.
pub fn parse_json_or_yaml(raw: &str) -> Option<Value> {
    let trimmed = raw.trim_start_matches('\u{FEFF}').trim_start();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        serde_json::from_str::<Value>(trimmed).ok()
    } else {
        parse_yaml(raw).ok()
    }
}

/// Extract inbound tag from legacy JSON (`tag`) or `tachyon/v1` YAML (`id`).
pub fn extract_inbound_tag(inb: &Value) -> &str {
    inb.get("tag")
        .or_else(|| inb.get("id"))
        .and_then(Value::as_str)
        .unwrap_or("")
}

/// Extract inbound listening port from legacy JSON (`listen_port`), v1 (`port`), or `listen` (`"host:port"`).
pub fn extract_inbound_port(inb: &Value) -> Option<u16> {
    inb.get("listen_port")
        .or_else(|| inb.get("port"))
        .and_then(Value::as_u64)
        .and_then(|p| u16::try_from(p).ok())
        .filter(|&p| p > 0)
        .or_else(|| {
            inb.get("listen")
                .and_then(Value::as_str)
                .and_then(|s| s.rsplit_once(':'))
                .and_then(|(_, ps)| ps.trim().parse::<u16>().ok())
                .filter(|&p| p > 0)
        })
}

/// Extract Clash/Controller API `(listen_addr, secret)` from either `tachyon/v1` (`/api`)
/// or legacy JSON (`/experimental/clash_api`).
pub fn extract_clash_api(val: &Value) -> Option<(&str, &str)> {
    if let Some(api_obj) = val.get("api").and_then(Value::as_object) {
        let listen = api_obj
            .get("listen")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        let secret = api_obj.get("secret").and_then(Value::as_str).unwrap_or("");
        return Some((listen, secret));
    }
    if let Some(clash_obj) = val
        .pointer("/experimental/clash_api")
        .and_then(Value::as_object)
    {
        let listen = clash_obj
            .get("external_controller")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        let secret = clash_obj
            .get("secret")
            .and_then(Value::as_str)
            .unwrap_or("");
        return Some((listen, secret));
    }
    None
}

pub fn strip_control_plane_sections(root: &Value) -> Value {
    let Some(obj) = root.as_object() else {
        return root.clone();
    };
    let mut out = Map::new();
    for (k, v) in obj {
        if !is_control_plane_key(k) {
            out.insert(k.clone(), v.clone());
        }
    }
    Value::Object(out)
}

pub fn extract_data_plane_sections(v1_doc: &Value) -> Map<String, Value> {
    let mut out = Map::new();
    let Some(obj) = v1_doc.as_object() else {
        return out;
    };
    for &k in DATA_PLANE_TOP_KEYS {
        if let Some(v) = obj.get(k) {
            out.insert(k.to_string(), v.clone());
        }
    }
    out
}

pub fn migrate_legacy_json_to_tachyon_v1(legacy: &Value) -> Value {
    let Some(src) = legacy.as_object() else {
        return serde_json::json!({ "schema": SCHEMA_V1_ID });
    };
    if src.get("schema").and_then(Value::as_str) == Some(SCHEMA_V1_ID) {
        return legacy.clone();
    }
    let mut out = Map::new();
    out.insert(
        "schema".to_string(),
        Value::String(SCHEMA_V1_ID.to_string()),
    );

    if let Some(log) = src.get("log") {
        out.insert("log".to_string(), log.clone());
    }

    if let Some(exp) = src.get("experimental").and_then(Value::as_object) {
        if let Some(clash) = exp.get("clash_api").and_then(Value::as_object) {
            let mut api = Map::new();
            for (k, v) in clash {
                let dst = match k.as_str() {
                    "external_controller" => "listen",
                    "external_ui" => "ui",
                    "external_ui_download_url" => "ui_url",
                    "external_ui_download_detour" => "ui_via",
                    "access_control_allow_origin" => "cors_origins",
                    "access_control_allow_private_network" => "cors_private",
                    other => other,
                };
                api.insert(dst.to_string(), v.clone());
            }
            if !api.is_empty() {
                out.insert("api".to_string(), Value::Object(api));
            }
        }
        if let Some(cache) = exp.get("cache_file").and_then(Value::as_object) {
            let mut state = Map::new();
            let mut persist = Vec::new();
            for (k, v) in cache {
                match k.as_str() {
                    "store_fakeip" if v.as_bool() == Some(true) => {
                        persist.push(Value::String("fakeip".to_string()));
                    }
                    "store_dns" if v.as_bool() == Some(true) => {
                        persist.push(Value::String("dns".to_string()));
                    }
                    "store_rdrc" if v.as_bool() == Some(true) => {
                        persist.push(Value::String("rdrc".to_string()));
                    }
                    "store_fakeip" | "store_dns" | "store_rdrc" => {}
                    _ => {
                        state.insert(k.clone(), v.clone());
                    }
                }
            }
            if !persist.is_empty() {
                state.insert("persist".to_string(), Value::Array(persist));
            }
            if !state.is_empty() {
                out.insert("state".to_string(), Value::Object(state));
            }
        }
    }

    if let Some(inbs) = src.get("inbounds").and_then(Value::as_array) {
        let listeners: Vec<Value> = inbs.iter().map(migrate_inbound_to_listener).collect();
        if !listeners.is_empty() {
            out.insert("listeners".to_string(), Value::Array(listeners));
        }
    }

    let mut upstreams = Vec::new();
    if let Some(outs) = src.get("outbounds").and_then(Value::as_array) {
        for o in outs {
            upstreams.push(migrate_outbound_to_upstream(o));
        }
    }
    if let Some(eps) = src.get("endpoints").and_then(Value::as_array) {
        for ep in eps {
            upstreams.push(migrate_outbound_to_upstream(ep));
        }
    }
    if !upstreams.is_empty() {
        out.insert("upstreams".to_string(), Value::Array(upstreams));
    }

    if let Some(dns) = src.get("dns").and_then(Value::as_object) {
        out.insert("dns".to_string(), migrate_dns_to_v1(dns));
    }

    if let Some(route) = src.get("route").and_then(Value::as_object) {
        out.insert("routing".to_string(), migrate_route_to_v1(route));
    }

    let mut sys = Map::new();
    for (src_k, dst_k) in [
        ("ntp", "ntp"),
        ("certificate", "certificates"),
        ("network_namespaces", "netns"),
        ("http_clients", "http_clients"),
    ] {
        if let Some(v) = src.get(src_k) {
            sys.insert(dst_k.to_string(), v.clone());
        }
    }
    if !sys.is_empty() {
        out.insert("system".to_string(), Value::Object(sys));
    }

    Value::Object(out)
}

fn migrate_inbound_to_listener(inb: &Value) -> Value {
    let Some(src) = inb.as_object() else {
        return inb.clone();
    };
    let mut dst = Map::new();
    if let Some(tag) = src.get("tag") {
        dst.insert("id".to_string(), tag.clone());
    }
    if let Some(ty) = src.get("type") {
        dst.insert("type".to_string(), ty.clone());
    }
    if let (Some(addr), Some(port)) = (
        src.get("listen").and_then(Value::as_str),
        src.get("listen_port").and_then(Value::as_u64),
    ) {
        let ep = if addr.contains(':') && !addr.starts_with('[') {
            format!("[{addr}]:{port}")
        } else {
            format!("{addr}:{port}")
        };
        dst.insert("listen".to_string(), Value::String(ep));
    }
    for (k, v) in src {
        if matches!(k.as_str(), "tag" | "type") {
            continue;
        }
        if (k == "listen" || k == "listen_port") && dst.contains_key("listen") {
            continue;
        }
        dst.insert(k.clone(), v.clone());
    }
    Value::Object(dst)
}

fn migrate_outbound_to_upstream(outb: &Value) -> Value {
    let Some(src) = outb.as_object() else {
        return outb.clone();
    };
    let mut dst = Map::new();
    if let Some(tag) = src.get("tag") {
        dst.insert("id".to_string(), tag.clone());
    }
    if let Some(ty) = src.get("type").and_then(Value::as_str) {
        let mapped_ty = match ty {
            "selector" => "select",
            "urltest" => match src.get("mode").and_then(Value::as_str) {
                Some("failover") => "fallback",
                Some("round_robin") => "balance",
                Some("priority") => "priority",
                _ => "auto",
            },
            other => other,
        };
        dst.insert("type".to_string(), Value::String(mapped_ty.to_string()));
    }
    if let (Some(srv), Some(port)) = (
        src.get("server").and_then(Value::as_str),
        src.get("server_port").and_then(Value::as_u64),
    ) {
        let ep = if srv.contains(':') && !srv.starts_with('[') {
            format!("[{srv}]:{port}")
        } else {
            format!("{srv}:{port}")
        };
        dst.insert("server".to_string(), Value::String(ep));
    }
    for (k, v) in src {
        match k.as_str() {
            "tag" | "type" => {}
            "server" | "server_port" if dst.contains_key("server") => {}
            "detour" => {
                dst.insert("via".to_string(), v.clone());
            }
            "outbounds" => {
                dst.insert("members".to_string(), v.clone());
            }
            "multiplex" => {
                dst.insert("mux".to_string(), v.clone());
            }
            "flow" if v.as_str() == Some("xtls-rprx-vision") => {
                dst.insert("flow".to_string(), Value::String("vision".to_string()));
            }
            "mode"
                if matches!(v.as_str(), Some("failover" | "round_robin" | "priority"))
                    && matches!(
                        dst.get("type").and_then(Value::as_str),
                        Some("fallback" | "balance" | "priority")
                    ) => {}
            _ => {
                dst.insert(k.clone(), v.clone());
            }
        }
    }
    Value::Object(dst)
}

fn migrate_dns_to_v1(dns: &Map<String, Value>) -> Value {
    let mut out = Map::new();
    let mut servers = Vec::new();
    let mut fakeip_obj: Option<Map<String, Value>> = None;

    if let Some(srvs) = dns.get("servers").and_then(Value::as_array) {
        for srv in srvs {
            let Some(m) = srv.as_object() else {
                servers.push(srv.clone());
                continue;
            };
            if m.get("type").and_then(Value::as_str) == Some("fakeip")
                && m.get("tag").and_then(Value::as_str) == Some("fakeip")
            {
                let mut f = Map::new();
                f.insert("enabled".to_string(), Value::Bool(true));
                if let Some(c4) = m.get("inet4_range") {
                    f.insert("cidr4".to_string(), c4.clone());
                }
                if let Some(c6) = m.get("inet6_range") {
                    f.insert("cidr6".to_string(), c6.clone());
                }
                fakeip_obj = Some(f);
                continue;
            }
            let mut dst = Map::new();
            if let Some(tag) = m.get("tag") {
                dst.insert("id".to_string(), tag.clone());
            }
            for (k, v) in m {
                if k == "tag" {
                    continue;
                }
                if k == "detour" {
                    dst.insert("via".to_string(), v.clone());
                } else {
                    dst.insert(k.clone(), v.clone());
                }
            }
            servers.push(Value::Object(dst));
        }
    }

    if let Some(fk) = fakeip_obj {
        out.insert("fakeip".to_string(), Value::Object(fk));
    }
    if !servers.is_empty() {
        out.insert("servers".to_string(), Value::Array(servers));
    }
    if let Some(rules) = dns.get("rules").and_then(Value::as_array) {
        let migrated_rules: Vec<Value> =
            rules.iter().map(|r| migrate_rule_to_v1(r, true)).collect();
        out.insert("rules".to_string(), Value::Array(migrated_rules));
    }
    for (k, v) in dns {
        match k.as_str() {
            "servers" | "rules" => {}
            "final" => {
                out.insert("default".to_string(), v.clone());
            }
            _ => {
                out.insert(k.clone(), v.clone());
            }
        }
    }
    Value::Object(out)
}

fn migrate_route_to_v1(route: &Map<String, Value>) -> Value {
    let mut out = Map::new();
    if let Some(rs_arr) = route.get("rule_set").and_then(Value::as_array) {
        let mut rs_map = Map::new();
        for item in rs_arr {
            if let Some(m) = item.as_object()
                && let Some(tag) = m.get("tag").and_then(Value::as_str)
            {
                let mut rest = m.clone();
                rest.remove("tag");
                if rest.get("type").and_then(Value::as_str) == Some("remote")
                    && rest.len() <= 3
                    && let Some(url) = rest.get("url").and_then(Value::as_str)
                {
                    rs_map.insert(tag.to_string(), Value::String(url.to_string()));
                } else if rest.get("type").and_then(Value::as_str) == Some("local")
                    && rest.len() <= 3
                    && let Some(path) = rest.get("path").and_then(Value::as_str)
                {
                    rs_map.insert(tag.to_string(), Value::String(path.to_string()));
                } else {
                    rs_map.insert(tag.to_string(), Value::Object(rest));
                }
            }
        }
        if !rs_map.is_empty() {
            out.insert("rulesets".to_string(), Value::Object(rs_map));
        }
    }

    if let Some(rules) = route.get("rules").and_then(Value::as_array) {
        let migrated_rules: Vec<Value> =
            rules.iter().map(|r| migrate_rule_to_v1(r, false)).collect();
        out.insert("rules".to_string(), Value::Array(migrated_rules));
    }

    for (k, v) in route {
        match k.as_str() {
            "rule_set" | "rules" => {}
            "final" => {
                out.insert("default".to_string(), v.clone());
            }
            "default_domain_resolver" => {
                out.insert("default_resolver".to_string(), v.clone());
            }
            _ => {
                out.insert(k.clone(), v.clone());
            }
        }
    }
    Value::Object(out)
}

fn migrate_rule_to_v1(rule: &Value, is_dns: bool) -> Value {
    let Some(m) = rule.as_object() else {
        return rule.clone();
    };
    let target = if is_dns {
        m.get("server")
            .and_then(Value::as_str)
            .or_else(|| m.get("action").and_then(Value::as_str))
    } else {
        m.get("outbound")
            .and_then(Value::as_str)
            .or_else(|| m.get("action").and_then(Value::as_str))
    };

    let action_str = m.get("action").and_then(Value::as_str);
    let allow_dsl = if is_dns {
        (m.contains_key("server") && matches!(action_str, None | Some("route")))
            || (!m.contains_key("server") && action_str == Some("reject"))
    } else {
        !m.contains_key("server")
    };

    let dsl_token_safe = |s: &str| {
        let trimmed = s.trim();
        !trimmed.is_empty()
            && !trimmed.contains([',', '&', '+', '\n', '\r'])
            && !trimmed.contains("->")
    };

    if allow_dsl
        && let Some(t) = target
        && dsl_token_safe(t)
        && m.get("invert").and_then(Value::as_bool) != Some(true)
        && m.get("type").is_none()
    {
        let mut preds = Vec::new();
        let mut convertible = true;
        for (k, v) in m {
            if matches!(k.as_str(), "outbound" | "server" | "action") {
                continue;
            }
            let dsl_key = match k.as_str() {
                "protocol" => Some("protocol"),
                "rule_set" => Some("ruleset"),
                "domain" => Some("domain"),
                "domain_suffix" => Some("suffix"),
                "domain_keyword" => Some("keyword"),
                "ip_cidr" => Some("cidr"),
                "source_ip_cidr" => Some("src_cidr"),
                "inbound" => Some("listener"),
                "network" => Some("network"),
                "port" => Some("port"),
                "clash_mode" => Some("clash_mode"),
                "ip_is_private" if v.as_bool() == Some(true) => {
                    preds.push("ip_private".to_string());
                    continue;
                }
                "source_ip_is_private" if v.as_bool() == Some(true) => {
                    preds.push("src_ip_private".to_string());
                    continue;
                }
                _ => None,
            };
            let Some(dk) = dsl_key else {
                convertible = false;
                break;
            };
            let val_s = match v {
                Value::String(s) => {
                    if !dsl_token_safe(s) {
                        convertible = false;
                        break;
                    }
                    s.trim().to_string()
                }
                Value::Number(n) => n.to_string(),
                Value::Array(arr) => {
                    let parts: Vec<String> = arr
                        .iter()
                        .filter_map(|x| {
                            x.as_str()
                                .filter(|s| dsl_token_safe(s))
                                .map(|s| s.trim().to_string())
                                .or_else(|| x.as_u64().map(|n| n.to_string()))
                        })
                        .collect();
                    if parts.len() != arr.len() || parts.is_empty() {
                        convertible = false;
                        break;
                    }
                    parts.join(",")
                }
                _ => {
                    convertible = false;
                    break;
                }
            };
            preds.push(format!("{dk}:{val_s}"));
        }
        if convertible && !preds.is_empty() {
            return Value::String(format!("{} -> {t}", preds.join(" & ")));
        }
    }

    let mut dst = Map::new();
    for (k, v) in m {
        match k.as_str() {
            "outbound" => {
                dst.insert("to".to_string(), v.clone());
            }
            "server" => {
                let dst_key = if is_dns { "to" } else { "server" };
                dst.insert(dst_key.to_string(), v.clone());
            }
            "rule_set" => {
                dst.insert("ruleset".to_string(), v.clone());
            }
            "ip_cidr" => {
                dst.insert("cidr".to_string(), v.clone());
            }
            "source_ip_cidr" => {
                dst.insert("src_cidr".to_string(), v.clone());
            }
            "inbound" => {
                dst.insert("listener".to_string(), v.clone());
            }
            _ => {
                dst.insert(k.clone(), v.clone());
            }
        }
    }
    Value::Object(dst)
}

fn overlay_item_id_or_tag(v: &Value) -> Option<&str> {
    let obj = v.as_object()?;
    obj.get("tag")
        .or_else(|| obj.get("id"))
        .and_then(Value::as_str)
}

fn merge_tagged_array(base: &mut Vec<Value>, overlay: &[Value]) {
    for o_item in overlay {
        if let Some(o_key) = overlay_item_id_or_tag(o_item)
            && let Some(pos) = base
                .iter()
                .position(|b| overlay_item_id_or_tag(b) == Some(o_key))
        {
            merge_config_overlay(&mut base[pos], o_item);
            continue;
        }
        base.push(o_item.clone());
    }
}

/// Deep-merge a user overlay JSON/YAML value onto a base `tachyon-core` config.
pub fn merge_config_overlay(base: &mut Value, overlay: &Value) {
    match (base, overlay) {
        (Value::Object(b_map), Value::Object(o_map)) => {
            for (k, o_val) in o_map {
                if let Some(b_val) = b_map.get_mut(k) {
                    if matches!(
                        k.as_str(),
                        "inbounds"
                            | "outbounds"
                            | "listeners"
                            | "upstreams"
                            | "sources"
                            | "servers"
                            | "endpoints"
                    ) && b_val.is_array()
                        && o_val.is_array()
                    {
                        merge_tagged_array(
                            b_val.as_array_mut().unwrap(),
                            o_val.as_array().unwrap(),
                        );
                    } else {
                        merge_config_overlay(b_val, o_val);
                    }
                } else {
                    b_map.insert(k.clone(), o_val.clone());
                }
            }
        }
        (b_val, o_val) => {
            *b_val = o_val.clone();
        }
    }
}

/// Return true when an overlay value uses `tachyon/v1` top-level keys
/// (`schema: "tachyon/v1"`, `upstreams`, `listeners`, `routing`, `sources`, `api`, `state`, `system`).
pub fn is_tachyon_v1_overlay(val: &Value) -> bool {
    let Some(obj) = val.as_object() else {
        return false;
    };
    if obj.get("schema").and_then(Value::as_str) == Some(SCHEMA_V1_ID) {
        return true;
    }
    let has_v1 = obj.keys().any(|k| {
        matches!(
            k.as_str(),
            "upstreams" | "listeners" | "routing" | "sources" | "api" | "state" | "system"
        )
    });
    let has_legacy = obj.keys().any(|k| {
        matches!(
            k.as_str(),
            "outbounds" | "inbounds" | "endpoints" | "route" | "experimental"
        )
    });
    has_v1 && !has_legacy
}

/// Migrate a compiled legacy IR to `tachyon/v1` and apply `overlay_path` at the right layer:
/// legacy overlays (`outbounds`/`inbounds`) merge before migration; `tachyon/v1` overlays (`upstreams`/
/// `listeners`/`routing`) merge after migration so hot-reload keeps `--overlay` behavior identically.
pub fn compile_legacy_ir_to_tachyon_v1_with_overlay(
    ir: &Value,
    overlay_path: &str,
) -> anyhow::Result<Value> {
    let clean = overlay_path.trim();
    if clean.is_empty() {
        return Ok(migrate_legacy_json_to_tachyon_v1(ir));
    }
    let raw = std::fs::read_to_string(clean)
        .map_err(|e| anyhow::anyhow!("read overlay '{clean}': {e}"))?;
    if raw.trim().is_empty() {
        return Ok(migrate_legacy_json_to_tachyon_v1(ir));
    }
    let ov_val = parse_json_or_yaml(&raw)
        .ok_or_else(|| anyhow::anyhow!("parse overlay '{clean}': invalid JSON/YAML"))?;
    let Some(ov_obj) = ov_val.as_object() else {
        return Ok(migrate_legacy_json_to_tachyon_v1(ir));
    };

    let mut legacy_ov = Map::new();
    let mut v1_ov = Map::new();
    for (k, v) in ov_obj {
        match k.as_str() {
            "schema" | "upstreams" | "listeners" | "routing" | "sources" | "api" | "state"
            | "system" => {
                v1_ov.insert(k.clone(), v.clone());
            }
            "outbounds" | "inbounds" | "endpoints" | "route" | "experimental" => {
                legacy_ov.insert(k.clone(), v.clone());
            }
            _ if is_tachyon_v1_overlay(&ov_val) => {
                v1_ov.insert(k.clone(), v.clone());
            }
            _ => {
                legacy_ov.insert(k.clone(), v.clone());
            }
        }
    }

    let mut working_ir = ir.clone();
    if !legacy_ov.is_empty() {
        merge_config_overlay(&mut working_ir, &Value::Object(legacy_ov));
    }
    let mut v1 = migrate_legacy_json_to_tachyon_v1(&working_ir);
    if !v1_ov.is_empty() {
        merge_config_overlay(&mut v1, &Value::Object(v1_ov));
    }
    Ok(v1)
}

/// Apply an optional overlay file (`.yaml`/`.yml`/`.json`) onto `base` if non-empty and readable.
pub fn apply_overlay_file_to_value(base: &mut Value, overlay_path: &str) -> anyhow::Result<bool> {
    let clean = overlay_path.trim();
    if clean.is_empty() {
        return Ok(false);
    }
    let raw = std::fs::read_to_string(clean)
        .map_err(|e| anyhow::anyhow!("read overlay '{clean}': {e}"))?;
    if raw.trim().is_empty() {
        return Ok(false);
    }
    let ov_val = parse_json_or_yaml(&raw)
        .ok_or_else(|| anyhow::anyhow!("parse overlay '{clean}': invalid JSON/YAML"))?;
    merge_config_overlay(base, &ov_val);
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn compact_seq_with_comma_dsl_stays_one_string() {
        // A rule DSL with commas must not be split by the flow-sequence comma.
        let doc = json!({
            "dns": { "rules": ["domain:cloudflare-dns.com,dns.google -> dns-bootstrap"] },
        });
        let emitted = to_yaml_string(&doc);
        assert!(
            !emitted.contains("[domain:"),
            "unquoted DSL in flow seq: {emitted}"
        );
        let reparsed = parse_yaml(&emitted).expect("reparse emitted");
        assert_eq!(reparsed, doc);
    }

    #[test]
    fn test_migrate_rule_to_v1_preserves_route_resolve_server_and_dns_evaluate() {
        let route_with_reject = json!({
            "action": "resolve",
            "inbound": ["srv-1"],
            "server": "dns-remote",
            "reject_unresolved_direct": true
        });
        let migrated_with_reject = migrate_rule_to_v1(&route_with_reject, false);
        assert!(migrated_with_reject.is_object());
        assert_eq!(migrated_with_reject["action"], json!("resolve"));
        assert_eq!(migrated_with_reject["server"], json!("dns-remote"));
        assert_eq!(migrated_with_reject["listener"], json!(["srv-1"]));
        assert_eq!(
            migrated_with_reject["reject_unresolved_direct"],
            json!(true)
        );
        assert!(migrated_with_reject.get("to").is_none());

        let route_plain = json!({
            "action": "resolve",
            "inbound": ["srv-1"],
            "server": "dns-remote"
        });
        let migrated_plain = migrate_rule_to_v1(&route_plain, false);
        assert!(migrated_plain.is_object());
        assert_eq!(migrated_plain["action"], json!("resolve"));
        assert_eq!(migrated_plain["server"], json!("dns-remote"));
        assert_eq!(migrated_plain["listener"], json!(["srv-1"]));
        assert!(migrated_plain.get("to").is_none());

        let dns_eval = json!({
            "action": "evaluate",
            "domain_suffix": ["ru"],
            "server": "dns-sec-ru"
        });
        let migrated_eval = migrate_rule_to_v1(&dns_eval, true);
        assert!(
            migrated_eval.is_object(),
            "evaluate rule must not collapse to compact DSL: {migrated_eval:?}"
        );
        assert_eq!(migrated_eval["action"], json!("evaluate"));
        assert_eq!(migrated_eval["to"], json!("dns-sec-ru"));
        assert_eq!(migrated_eval["domain_suffix"], json!(["ru"]));

        // Rule values containing DSL separators (',', '&', '+', '->') must stay structured mappings.
        let keyword_with_sep = json!({
            "domain_keyword": ["foo&bar,baz+qux->end"],
            "outbound": "sec-1"
        });
        let migrated_sep = migrate_rule_to_v1(&keyword_with_sep, false);
        assert!(
            migrated_sep.is_object(),
            "rule with DSL metacharacters must stay structured: {migrated_sep:?}"
        );
        assert_eq!(
            migrated_sep["domain_keyword"],
            json!(["foo&bar,baz+qux->end"])
        );
        assert_eq!(migrated_sep["to"], json!("sec-1"));
    }

    fn find_tachyon_core_binary() -> Option<std::path::PathBuf> {
        if let Some(raw) = std::env::var_os("TACHYON_CORE_BIN") {
            let p = std::path::PathBuf::from(raw);
            if p.is_file() {
                return Some(p);
            }
        }
        let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        #[cfg(windows)]
        const CANDIDATES: &[&str] = &[
            "../tachyon-core/target/debug/tachyon-core.exe",
            "../tachyon-core/target/release/tachyon-core.exe",
        ];
        #[cfg(not(windows))]
        const CANDIDATES: &[&str] = &[
            "../tachyon-core/target/debug/tachyon-core",
            "../tachyon-core/target/release/tachyon-core",
            "../tachyon-core/target/x86_64-unknown-linux-musl/release/tachyon-core",
        ];
        for rel in CANDIDATES {
            let p = manifest_dir.join(rel);
            if p.is_file() {
                return Some(p);
            }
        }
        None
    }

    #[test]
    fn compiled_store_yaml_v1_roundtrips_and_passes_real_core_check() {
        let mut default_store = crate::store::RouterStoreData::default();
        default_store.settings.dns_type = "doh".to_string();
        default_store.settings.dns_servers = vec![
            "https://1.1.1.1/dns-query".to_string(),
            "https://8.8.8.8/dns-query".to_string(),
        ];

        let mut multi_store = crate::store::RouterStoreData::default();
        multi_store.settings.proxy_mode = "tun".to_string();
        multi_store.settings.dns_type = "dot".to_string();
        multi_store.settings.dns_servers = vec![
            "tls://dns.quad9.net".to_string(),
            "tls://1.1.1.1".to_string(),
        ];
        multi_store.settings.fakeip_enabled = true;
        multi_store.outbound_sources = vec![
            crate::store::OutboundSource {
                id: "vless_1".to_string(),
                enabled: true,
                source_type: "vless".to_string(),
                server: "198.51.100.10".to_string(),
                server_port: 443,
                uuid: "11111111-1111-1111-1111-111111111111".to_string(),
                tls_sni: "example.com".to_string(),
                flow: "xtls-rprx-vision".to_string(),
                ..Default::default()
            },
            crate::store::OutboundSource {
                id: "vmess_1".to_string(),
                enabled: true,
                source_type: "vmess".to_string(),
                server: "198.51.100.11".to_string(),
                server_port: 8443,
                uuid: "11111111-1111-1111-1111-111111111111".to_string(),
                transport: "ws".to_string(),
                transport_path: "/ws".to_string(),
                ..Default::default()
            },
            crate::store::OutboundSource {
                id: "trojan_1".to_string(),
                enabled: true,
                source_type: "trojan".to_string(),
                server: "198.51.100.12".to_string(),
                server_port: 443,
                password: "secret-password".to_string(),
                tls_sni: "trojan.example".to_string(),
                ..Default::default()
            },
            crate::store::OutboundSource {
                id: "ss_1".to_string(),
                enabled: true,
                source_type: "shadowsocks".to_string(),
                server: "198.51.100.13".to_string(),
                server_port: 8388,
                method: "aes-256-gcm".to_string(),
                password: "ss-password".to_string(),
                ..Default::default()
            },
            crate::store::OutboundSource {
                id: "hy2_1".to_string(),
                enabled: true,
                source_type: "hysteria2".to_string(),
                server: "198.51.100.14".to_string(),
                server_port: 443,
                password: "hy2-password".to_string(),
                tls_sni: "hy2.example".to_string(),
                ..Default::default()
            },
            crate::store::OutboundSource {
                id: "tuic_1".to_string(),
                enabled: true,
                source_type: "tuic".to_string(),
                server: "198.51.100.15".to_string(),
                server_port: 443,
                uuid: "11111111-1111-1111-1111-111111111111".to_string(),
                password: "tuic-password".to_string(),
                tls_sni: "tuic.example".to_string(),
                ..Default::default()
            },
            crate::store::OutboundSource {
                id: "anytls_1".to_string(),
                enabled: true,
                source_type: "anytls".to_string(),
                server: "198.51.100.16".to_string(),
                server_port: 443,
                password: "anytls-password".to_string(),
                tls_sni: "any.example".to_string(),
                ..Default::default()
            },
            crate::store::OutboundSource {
                id: "mieru_1".to_string(),
                enabled: true,
                source_type: "mieru".to_string(),
                server: "198.51.100.17".to_string(),
                server_port: 8011,
                username: "u1".to_string(),
                password: "p1".to_string(),
                mieru_transport: "UDP".to_string(),
                ..Default::default()
            },
            crate::store::OutboundSource {
                id: "tewfai_1".to_string(),
                enabled: true,
                source_type: "tewfai".to_string(),
                server: "198.51.100.18".to_string(),
                server_port: 443,
                uuid: "11111111-1111-1111-1111-111111111111".to_string(),
                tewfai_transport: "tcp,quic".to_string(),
                tewfai_desync_enabled: true,
                ..Default::default()
            },
            crate::store::OutboundSource {
                id: "mtproto_1".to_string(),
                enabled: true,
                source_type: "mtproto".to_string(),
                server: "198.51.100.19".to_string(),
                server_port: 443,
                password: "0123456789abcdef0123456789abcdef".to_string(),
                ..Default::default()
            },
            crate::store::OutboundSource {
                id: "desync_1".to_string(),
                enabled: true,
                source_type: "desync".to_string(),
                desync_preset: "auto".to_string(),
                ..Default::default()
            },
            crate::store::OutboundSource {
                id: "sub_1".to_string(),
                enabled: true,
                name: "Sub Test".to_string(),
                source_type: "subscription".to_string(),
                subscription_urls: vec!["https://sub.example/list?a=1&b=2,3".to_string()],
                cached_nodes: vec![crate::store::ParsedProxyNode {
                    tag: "sub_1_node1".to_string(),
                    protocol: "vless".to_string(),
                    server: "2001:db8::1".to_string(),
                    server_port: 443,
                    country: "NL".to_string(),
                    raw_uri: "vless://11111111-1111-1111-1111-111111111111@[2001:db8::1]:443?sni=a,b#Node Name [RU]".to_string(),
                    outbound_json: json!({
                        "type": "vless",
                        "tag": "sub_1_node1",
                        "server": "2001:db8::1",
                        "server_port": 443,
                        "uuid": "11111111-1111-1111-1111-111111111111"
                    }),
                }],
                ..Default::default()
            },
        ];
        multi_store.balancers = vec![
            crate::store::BalancerConfig {
                id: "bal_auto".to_string(),
                name: "Auto Balance".to_string(),
                enabled: true,
                balancer_type: "urltest".to_string(),
                mode: "least_test".to_string(),
                ..Default::default()
            },
            crate::store::BalancerConfig {
                id: "bal_prio".to_string(),
                name: "Priority Balance".to_string(),
                enabled: true,
                balancer_type: "priority".to_string(),
                mode: "priority".to_string(),
                ..Default::default()
            },
        ];
        multi_store.sections = vec![crate::store::RoutingSection {
            id: "Main".to_string(),
            enabled: true,
            label: "Main".to_string(),
            action: "proxy".to_string(),
            connection_type: "proxy".to_string(),
            balancer_refs: vec!["bal_auto".to_string()],
            outbound_source_refs: vec![
                "vless_1".to_string(),
                "vmess_1".to_string(),
                "trojan_1".to_string(),
                "ss_1".to_string(),
                "hy2_1".to_string(),
                "tuic_1".to_string(),
                "anytls_1".to_string(),
                "mieru_1".to_string(),
                "tewfai_1".to_string(),
                "mtproto_1".to_string(),
                "desync_1".to_string(),
                "sub_1".to_string(),
            ],
            user_domains: vec![
                "blocked.example".to_string(),
                "second.example".to_string(),
                "keyword:bad&kw,split+me->x".to_string(),
            ],
            user_subnets: vec!["2001:db8::/32".to_string()],
            ..Default::default()
        }];

        let core_bin = find_tachyon_core_binary();
        if std::env::var("TACHYON_REQUIRE_CORE_CHECK").as_deref() == Ok("1") {
            assert!(
                core_bin.is_some(),
                "TACHYON_REQUIRE_CORE_CHECK=1 but tachyon-core binary not found (set TACHYON_CORE_BIN)"
            );
        }

        let tmp_dir = std::env::temp_dir().join(format!("tachyon_yaml_e2e_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tmp_dir);

        let mut last_multi_ir = None;
        for (name, st) in [("default", &default_store), ("multi", &multi_store)] {
            let ir = crate::config_gen::compile_core_config(st)
                .unwrap_or_else(|e| panic!("{name}: compile_core_config failed: {e}"));
            let v1 = migrate_legacy_json_to_tachyon_v1(&ir);
            let yaml_text = to_yaml_string(&v1);
            let reparsed = parse_yaml(&yaml_text)
                .unwrap_or_else(|e| panic!("{name}: parse_yaml failed: {e}\n{yaml_text}"));
            assert_eq!(reparsed, v1, "{name}: YAML roundtrip mismatch");

            let unified_map = crate::store::build_unified_tachyon_yaml_map(st);
            for cp_key in ["router", "devices", "policies", "telegram"] {
                assert!(
                    unified_map.contains_key(cp_key),
                    "{name}: unified tachyon.yaml missing control-plane section '{cp_key}'"
                );
            }
            let unified_val = Value::Object(unified_map);
            let unified_yaml = to_yaml_string(&unified_val);
            let reparsed_unified = parse_yaml(&unified_yaml).unwrap_or_else(|e| {
                panic!("{name}: unified parse_yaml failed: {e}\n{unified_yaml}")
            });
            assert_eq!(
                reparsed_unified, unified_val,
                "{name}: unified tachyon.yaml roundtrip mismatch"
            );

            if let Some(ref bin) = core_bin {
                for (kind, text) in [("dp", &yaml_text), ("unified", &unified_yaml)] {
                    let path = tmp_dir.join(format!("{name}_{kind}.yaml"));
                    std::fs::write(&path, text.as_bytes()).expect("write yaml");
                    let out = std::process::Command::new(bin)
                        .arg("check")
                        .arg("-c")
                        .arg(&path)
                        .output()
                        .unwrap_or_else(|e| panic!("failed to run {}: {e}", bin.display()));
                    assert!(
                        out.status.success(),
                        "{name} ({kind}): tachyon-core check failed:\nstdout: {}\nstderr: {}\nyaml:\n{}",
                        String::from_utf8_lossy(&out.stdout),
                        String::from_utf8_lossy(&out.stderr),
                        text
                    );
                }
            }
            if name == "multi" {
                last_multi_ir = Some(ir);
            }
        }

        // Verify write_core_runtime_config_if_changed repairs a corrupted rc.19 unified tachyon.yaml
        // while keeping router control-plane data intact and passing real tachyon-core check.
        let repaired_path = tmp_dir.join("repaired_tachyon.yaml");
        let broken_rc19 = "schema: tachyon/v1\nrouter:\n  custom_marker: keep-me\ndns:\n  rules: [domain:cloudflare-dns.com,dns.google -> dns-bootstrap]\n";
        std::fs::write(&repaired_path, broken_rc19.as_bytes()).expect("write broken rc.19 yaml");
        let multi_ir = last_multi_ir.expect("multi IR");
        let written = crate::core_mgr::CoreManager::write_core_runtime_config_if_changed(
            &repaired_path,
            &multi_ir,
        )
        .expect("write_core_runtime_config_if_changed must repair broken rc.19 yaml");
        assert!(written, "repaired unified tachyon.yaml must be written");
        let repaired_yaml = std::fs::read_to_string(&repaired_path).expect("read repaired yaml");
        assert!(
            repaired_yaml.contains("custom_marker: keep-me"),
            "repaired YAML must keep router control-plane fields: {repaired_yaml}"
        );
        assert!(
            !repaired_yaml.contains("[domain:"),
            "repaired YAML must quote comma DSL: {repaired_yaml}"
        );
        parse_yaml(&repaired_yaml).expect("repaired YAML parses cleanly");
        if let Some(ref bin) = core_bin {
            let out = std::process::Command::new(bin)
                .arg("check")
                .arg("-c")
                .arg(&repaired_path)
                .output()
                .unwrap_or_else(|e| panic!("failed to run {}: {e}", bin.display()));
            assert!(
                out.status.success(),
                "repaired unified tachyon.yaml failed tachyon-core check:\nstdout: {}\nstderr: {}\nyaml:\n{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr),
                repaired_yaml
            );
        }

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn compiled_ebpf_store_yaml_v1_roundtrips_and_passes_real_core_check() {
        let mut ebpf_store = crate::store::RouterStoreData::default();
        ebpf_store.settings.proxy_mode = "ebpf".to_string();
        ebpf_store.settings.ebpf_auto_fallback_tproxy = false;
        ebpf_store.settings.ebpf_interfaces = vec!["br-lan".to_string()];
        ebpf_store.settings.ebpf_stats_enabled = true;
        ebpf_store.settings.ebpf_dscp_enabled = true;
        ebpf_store.settings.ebpf_default_dscp = "cs0".to_string();
        ebpf_store.settings.ebpf_dscp_rules = vec![crate::store::EbpfDscpRule {
            protocol: "udp".to_string(),
            port: Some(3074),
            port_range: None,
            cidr: None,
            action: None,
            dscp: Some("ef".to_string()),
        }];

        let ir = crate::config_gen::compile_core_config(&ebpf_store)
            .expect("ebpf compile_core_config must succeed");
        let v1 = migrate_legacy_json_to_tachyon_v1(&ir);
        let listeners = v1
            .get("listeners")
            .and_then(Value::as_array)
            .expect("ebpf v1 listeners");
        let ebpf_listener = listeners
            .iter()
            .find(|l| l.get("type").and_then(Value::as_str) == Some("ebpf"))
            .expect("ebpf listener in tachyon/v1");
        assert_eq!(
            ebpf_listener.get("id").and_then(Value::as_str),
            Some("ebpf-in")
        );
        assert_eq!(
            ebpf_listener.get("dscp_enabled").and_then(Value::as_bool),
            Some(true)
        );

        let yaml_text = to_yaml_string(&v1);
        let reparsed = parse_yaml(&yaml_text).expect("ebpf YAML parse");
        assert_eq!(reparsed, v1, "ebpf YAML v1 roundtrip mismatch");

        let unified_val = Value::Object(crate::store::build_unified_tachyon_yaml_map(&ebpf_store));
        let unified_yaml = to_yaml_string(&unified_val);
        let reparsed_unified = parse_yaml(&unified_yaml).expect("ebpf unified YAML parse");
        assert_eq!(
            reparsed_unified, unified_val,
            "ebpf unified YAML v1 roundtrip mismatch"
        );

        if let Some(bin) = std::env::var_os("TACHYON_CORE_BIN").map(std::path::PathBuf::from) {
            let tmp_dir =
                std::env::temp_dir().join(format!("tachyon_ebpf_yaml_e2e_{}", std::process::id()));
            let _ = std::fs::create_dir_all(&tmp_dir);
            for (kind, text) in [("dp", &yaml_text), ("unified", &unified_yaml)] {
                let path = tmp_dir.join(format!("ebpf_{kind}.yaml"));
                std::fs::write(&path, text.as_bytes()).expect("write ebpf yaml");
                let out = std::process::Command::new(&bin)
                    .arg("check")
                    .arg("-c")
                    .arg(&path)
                    .output()
                    .unwrap_or_else(|e| panic!("failed to run {}: {e}", bin.display()));
                assert!(
                    out.status.success(),
                    "ebpf ({kind}): tachyon-core check failed:\nstdout: {}\nstderr: {}\nyaml:\n{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr),
                    text
                );
            }
            let _ = std::fs::remove_dir_all(&tmp_dir);
        }
    }

    #[test]
    fn test_compile_legacy_ir_with_v1_upstreams_overlay_preserves_balancer_fields() {
        let tmp_dir =
            std::env::temp_dir().join(format!("tachyon_overlay_v1_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp_dir);
        std::fs::create_dir_all(&tmp_dir).expect("mkdir");
        let ov_path = tmp_dir.join("overlay.json");
        std::fs::write(
            &ov_path,
            serde_json::to_string_pretty(&json!({
                "upstreams": [
                    {
                        "id": "bal-Ai-prioritet",
                        "balancer": {
                            "passive_check": false,
                            "early_abort": false
                        }
                    }
                ]
            }))
            .unwrap(),
        )
        .expect("write v1 overlay");

        let ir = json!({
            "outbounds": [
                {
                    "type": "urltest",
                    "tag": "bal-Ai-prioritet",
                    "mode": "priority",
                    "outbounds": ["primary-hy2", "backup-hy2"],
                    "balancer": {
                        "tiers": [["primary-hy2"], ["backup-hy2"]]
                    }
                }
            ]
        });

        let v1 = compile_legacy_ir_to_tachyon_v1_with_overlay(&ir, &ov_path.to_string_lossy())
            .expect("compile with v1 overlay");
        let up = v1["upstreams"]
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["id"] == "bal-Ai-prioritet")
            .expect("merged upstream");
        assert_eq!(up["balancer"]["passive_check"], json!(false));
        assert_eq!(up["balancer"]["early_abort"], json!(false));
        assert_eq!(
            up["balancer"]["tiers"],
            json!([["primary-hy2"], ["backup-hy2"]])
        );

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn packet_crlf_survives_yaml_roundtrip() {
        for sample in [
            "ABC\r\n",
            "GET / HTTP/1.1\r\nHost: example.com\r\nConnection: keep-alive\r\n\r\n",
            "\r",
            "line1\rline2",
            "\n",
            "a\n\n",
        ] {
            let input = json!({"packet": sample, "type": "str"});
            let yaml1 = to_yaml_string(&input);
            let parsed1 = parse_yaml(&yaml1).expect("parse emitted YAML");
            assert_eq!(parsed1["packet"], input["packet"], "pass1 for {sample:?}");

            let yaml2 = to_yaml_string(&parsed1);
            let parsed2 = parse_yaml(&yaml2).expect("parse re-emitted YAML");
            assert_eq!(parsed2["packet"], input["packet"], "pass2 for {sample:?}");
        }
    }
}
