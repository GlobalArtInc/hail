export type MessageParams = Record<string, string | number>;

interface PluralOption {
  selector: string;
  text: string;
}

const pluralRules = new Intl.PluralRules('en');
const numberFormat = new Intl.NumberFormat('en');

function matchingBrace(text: string, open: number): number {
  let depth = 0;
  for (let index = open; index < text.length; index += 1) {
    const char = text.charAt(index);
    if (char === '{') {
      depth += 1;
    } else if (char === '}') {
      depth -= 1;
      if (depth === 0) {
        return index;
      }
    }
  }
  throw new Error(`Unbalanced braces in message: ${text}`);
}

function parsePluralOptions(source: string): PluralOption[] {
  const options: PluralOption[] = [];
  let cursor = 0;
  while (cursor < source.length) {
    const open = source.indexOf('{', cursor);
    if (open === -1) {
      break;
    }
    const selector = source.slice(cursor, open).trim();
    const close = matchingBrace(source, open);
    options.push({ selector, text: source.slice(open + 1, close) });
    cursor = close + 1;
  }
  return options;
}

function lookup(params: MessageParams, name: string, message: string): string | number {
  const value = params[name];
  if (value === undefined) {
    throw new Error(`Missing message parameter "${name}" for: ${message}`);
  }
  return value;
}

function renderPlural(
  name: string,
  optionsSource: string,
  params: MessageParams,
  message: string,
): string {
  const raw = lookup(params, name, message);
  const count = Number(raw);
  if (Number.isNaN(count)) {
    throw new Error(`Parameter "${name}" is not a number for: ${message}`);
  }
  const options = parsePluralOptions(optionsSource);
  const exact = options.find((option) => option.selector === `=${String(count)}`);
  const chosen =
    exact ??
    options.find((option) => option.selector === pluralRules.select(count)) ??
    options.find((option) => option.selector === 'other');
  if (!chosen) {
    throw new Error(`Plural "${name}" has no matching option in: ${message}`);
  }
  return render(chosen.text.replaceAll('#', numberFormat.format(count)), params, message);
}

function render(template: string, params: MessageParams, message: string): string {
  let output = '';
  let cursor = 0;
  while (cursor < template.length) {
    const open = template.indexOf('{', cursor);
    if (open === -1) {
      output += template.slice(cursor);
      break;
    }
    output += template.slice(cursor, open);
    const close = matchingBrace(template, open);
    const inner = template.slice(open + 1, close);
    const firstComma = inner.indexOf(',');
    if (firstComma === -1) {
      output += String(lookup(params, inner.trim(), message));
    } else {
      const name = inner.slice(0, firstComma).trim();
      const rest = inner.slice(firstComma + 1);
      const secondComma = rest.indexOf(',');
      const kind = rest.slice(0, secondComma).trim();
      if (kind !== 'plural') {
        throw new Error(`Unsupported argument type "${kind}" in: ${message}`);
      }
      output += renderPlural(name, rest.slice(secondComma + 1), params, message);
    }
    cursor = close + 1;
  }
  return output;
}

export function formatMessage(message: string, params: MessageParams = {}): string {
  return render(message, params, message);
}

export function placeholderNames(message: string): string[] {
  const names = new Set<string>();
  const scan = (template: string): void => {
    let cursor = 0;
    while (cursor < template.length) {
      const open = template.indexOf('{', cursor);
      if (open === -1) {
        return;
      }
      const close = matchingBrace(template, open);
      const inner = template.slice(open + 1, close);
      const firstComma = inner.indexOf(',');
      if (firstComma === -1) {
        names.add(inner.trim());
      } else {
        names.add(inner.slice(0, firstComma).trim());
        const rest = inner.slice(firstComma + 1);
        const body = rest.slice(rest.indexOf(',') + 1);
        for (const option of parsePluralOptions(body)) {
          scan(option.text);
        }
      }
      cursor = close + 1;
    }
  };
  scan(message);
  return [...names];
}
