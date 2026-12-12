#!/usr/bin/env python3
import argparse
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SOURCE_DIR = ROOT / 'apps' / 'ios' / 'i18n'
OUTPUT = ROOT / 'apps' / 'ios' / 'Hail' / 'Resources' / 'Localizable.xcstrings'
SOURCE_TAG = 'en'
XCODE_LANGUAGES = {
    'en': 'en',
    'ru': 'ru',
    'sr-Latn': 'sr-Latn',
    'de': 'de',
    'es': 'es',
    'fr': 'fr',
    'pt-BR': 'pt-BR',
    'it': 'it',
    'pl': 'pl',
    'ja': 'ja',
    'zh-CN': 'zh-Hans',
    'tr': 'tr',
}
CATEGORIES = ('zero', 'one', 'two', 'few', 'many', 'other')
NAME = re.compile(r'\s*(\w+)\s*')
PLURAL = re.compile(r'\s*(\w+)\s*,\s*plural\s*,(.*)', re.S)
SELECTOR = re.compile(r'\s*(=\d+|\w+)\s*\{')


def closing_brace(text, open_index):
    depth = 0
    for index in range(open_index, len(text)):
        if text[index] == '{':
            depth += 1
        elif text[index] == '}':
            depth -= 1
            if depth == 0:
                return index
    raise ValueError('unbalanced braces')


def parse_branches(body):
    branches = {}
    cursor = 0
    while body[cursor:].strip():
        match = SELECTOR.match(body, cursor)
        if match is None:
            raise ValueError('malformed plural selector')
        end = closing_brace(body, match.end() - 1)
        selector = match.group(1)
        if selector == '=0':
            selector = 'zero'
        if selector not in CATEGORIES:
            raise ValueError(f'plural selector {selector} has no xcstrings category')
        if selector in branches:
            raise ValueError(f'plural selector {selector} appears twice')
        branches[selector] = parse_tokens(body[match.end():end], True)
        cursor = end + 1
    if 'other' not in branches:
        raise ValueError('plural has no other')
    return branches


def parse_tokens(text, in_plural):
    tokens = []
    literal = []

    def flush():
        if literal:
            tokens.append(('text', ''.join(literal)))
            literal.clear()

    cursor = 0
    while cursor < len(text):
        char = text[cursor]
        if char == '}':
            raise ValueError('unbalanced braces')
        if char == '#' and in_plural:
            flush()
            tokens.append(('count',))
            cursor += 1
            continue
        if char != '{':
            literal.append(char)
            cursor += 1
            continue
        end = closing_brace(text, cursor)
        inner = text[cursor + 1:end]
        flush()
        if NAME.fullmatch(inner):
            tokens.append(('var', inner.strip()))
        else:
            match = PLURAL.fullmatch(inner)
            if match is None:
                raise ValueError(f'unsupported placeholder {{{inner}}}')
            if in_plural:
                raise ValueError('nested plural')
            tokens.append(('plural', match.group(1), parse_branches(match.group(2))))
        cursor = end + 1
    flush()
    return tokens


def references_count(tokens, block):
    name = block[1]
    if any(token[0] == 'var' and token[1] == name for token in tokens):
        return True
    for branch in block[2].values():
        if any(token[0] == 'count' or (token[0] == 'var' and token[1] == name) for token in branch):
            return True
    return False


def parse(text):
    tokens = parse_tokens(text, False)
    blocks = [token for token in tokens if token[0] == 'plural']
    if len(blocks) > 1:
        raise ValueError('more than one plural block')
    if blocks and not references_count(tokens, blocks[0]):
        raise ValueError('plural block does not reference the number')
    return tokens


def variables(tokens):
    found = []
    for token in tokens:
        if token[0] == 'var':
            found.append(token[1])
        elif token[0] == 'plural':
            found.append(token[1])
            for category in token[2]:
                found.extend(variables(token[2][category]))
    return found


def numbering(tokens):
    order = {}
    for name in variables(tokens):
        order.setdefault(name, len(order) + 1)
    return order


def plural_variable(tokens):
    for token in tokens:
        if token[0] == 'plural':
            return token[1]
    return None


def render_tokens(tokens, order, count_name, escape):
    parts = []
    for token in tokens:
        if token[0] == 'text':
            parts.append(token[1].replace('%', '%%') if escape else token[1])
        elif token[0] == 'count':
            parts.append(f'%{order[count_name]}$lld')
        elif token[1] == count_name:
            parts.append(f'%{order[token[1]]}$lld')
        else:
            parts.append(f'%{order[token[1]]}$@')
    return ''.join(parts)


def string_unit(value):
    return {'stringUnit': {'state': 'translated', 'value': value}}


def localization(tokens, order):
    count_name = plural_variable(tokens)
    escape = any(token[0] != 'text' for token in tokens)
    if count_name is None:
        return string_unit(render_tokens(tokens, order, None, escape))
    index = next(position for position, token in enumerate(tokens) if token[0] == 'plural')
    before, after = tokens[:index], tokens[index + 1:]
    branches = tokens[index][2]
    plural = {}
    for category in CATEGORIES:
        if category in branches:
            joined = before + branches[category] + after
            plural[category] = string_unit(render_tokens(joined, order, count_name, escape))
    return {'variations': {'plural': plural}}


def load_catalogue(path):
    try:
        with open(path, encoding='utf-8') as handle:
            data = json.load(handle)
    except (OSError, ValueError) as error:
        raise ValueError(f'cannot read {path}: {error}')
    if not isinstance(data, dict):
        raise ValueError(f'{path}: not a JSON object')
    for key, value in data.items():
        if not isinstance(value, str) or value.strip() == '':
            raise ValueError(f'{path}: {key}: empty or not a string')
    return data


def build(directory):
    directory = Path(directory)
    source = load_catalogue(directory / f'{SOURCE_TAG}.json')
    parsed = {}
    for key, text in source.items():
        try:
            parsed[key] = parse(text)
        except ValueError as error:
            raise ValueError(f'{SOURCE_TAG}: {key}: {error}')
    orders = {key: numbering(tokens) for key, tokens in parsed.items()}
    strings = {
        key: {'extractionState': 'manual', 'localizations': {XCODE_LANGUAGES[SOURCE_TAG]: localization(parsed[key], orders[key])}}
        for key in source
    }
    for path in sorted(directory.glob('*.json')):
        tag = path.stem
        if tag == SOURCE_TAG:
            continue
        if tag not in XCODE_LANGUAGES:
            raise ValueError(f'{path.name}: not a known language tag')
        for key, text in load_catalogue(path).items():
            if key not in source:
                raise ValueError(f'{tag}: {key}: key is not in {SOURCE_TAG}.json')
            try:
                tokens = parse(text)
            except ValueError as error:
                raise ValueError(f'{tag}: {key}: {error}')
            if set(variables(tokens)) != set(orders[key]):
                raise ValueError(f'{tag}: {key}: placeholders differ from {SOURCE_TAG}.json')
            strings[key]['localizations'][XCODE_LANGUAGES[tag]] = localization(tokens, orders[key])
    for entry in strings.values():
        entry['localizations'] = dict(sorted(entry['localizations'].items()))
    return {'sourceLanguage': XCODE_LANGUAGES[SOURCE_TAG], 'strings': dict(sorted(strings.items())), 'version': '1.0'}


def render(document):
    return json.dumps(document, indent=2, ensure_ascii=False, separators=(',', ' : ')) + '\n'


def main(argv=None):
    parser = argparse.ArgumentParser(description='Generate Localizable.xcstrings from the iPhone app catalogues.')
    parser.add_argument('--check', action='store_true', help='compare with the committed file instead of writing it')
    parser.add_argument('--source-dir', type=Path, default=SOURCE_DIR)
    parser.add_argument('--output', type=Path, default=OUTPUT)
    args = parser.parse_args(argv)
    try:
        generated = render(build(args.source_dir))
    except ValueError as error:
        print(f'ERROR {error}', file=sys.stderr)
        return 1
    if args.check:
        try:
            committed = args.output.read_text(encoding='utf-8')
        except OSError as error:
            print(f'ERROR cannot read {args.output}: {error}', file=sys.stderr)
            return 1
        if committed != generated:
            print(f'ERROR {args.output} is out of date, run scripts/ios-strings.py', file=sys.stderr)
            return 1
        print('OK')
        return 0
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(generated, encoding='utf-8')
    print(f'wrote {args.output}')
    return 0


if __name__ == '__main__':
    sys.exit(main())
