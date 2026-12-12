#!/usr/bin/env python3
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CATALOGS = {
    'console': ROOT / 'console' / 'src' / 'i18n',
    'desktop': ROOT / 'apps' / 'desktop' / 'src' / 'i18n',
    'server': ROOT / 'crates' / 'hail-server' / 'locales',
    'ios': ROOT / 'apps' / 'ios' / 'i18n',
}
ENGLISH_ONLY = {'ios'}
SOURCE_TAG = 'en'
PLURALS = {
    'ru': {'one', 'few', 'many', 'other'},
    'sr-Latn': {'one', 'few', 'other'},
    'de': {'one', 'other'},
    'es': {'one', 'many', 'other'},
    'fr': {'one', 'many', 'other'},
    'pt-BR': {'one', 'many', 'other'},
    'it': {'one', 'many', 'other'},
    'pl': {'one', 'few', 'many', 'other'},
    'ja': {'other'},
    'zh-CN': {'other'},
    'tr': {'one', 'other'},
}
KEEP = [
    'Hail', 'SIP', 'DTMF', 'URI', 'TLS', 'SRTP', 'WebSocket', 'ETag', 'DND', 'MWI',
    'OIDC', 'IP', 'NAT', 'STUN', 'TURN', 'RTP', 'UDP', 'TCP',
]
PLURAL_OPENING = re.compile(r'\{\s*(\w+)\s*,\s*plural\s*,')
UNTRANSLATED_SHARE = 0.25


def load(path):
    with open(path, encoding='utf-8') as handle:
        return json.load(handle)


def closing_brace(text, open_index):
    depth = 0
    for index in range(open_index, len(text)):
        char = text[index]
        if char == '{':
            depth += 1
        elif char == '}':
            depth -= 1
            if depth == 0:
                return index
    return -1


def plural_blocks(text):
    found = []
    for match in PLURAL_OPENING.finditer(text):
        end = closing_brace(text, match.start())
        if end == -1:
            return None
        body = text[match.end():end]
        selectors = []
        cursor = 0
        while cursor < len(body):
            open_index = body.find('{', cursor)
            if open_index == -1:
                break
            close = closing_brace(body, open_index)
            if close == -1:
                return None
            selectors.append(body[cursor:open_index].strip())
            cursor = close + 1
        found.append((match.group(1), selectors))
    return found


def simple_params(text):
    stripped = text
    for match in sorted(PLURAL_OPENING.finditer(text), key=lambda found: -found.start()):
        end = closing_brace(text, match.start())
        if end != -1:
            stripped = stripped[:match.start()] + stripped[end + 1:]
    return sorted(re.findall(r'\{(\w+)\}', stripped))


def balanced(text):
    depth = 0
    for char in text:
        if char == '{':
            depth += 1
        elif char == '}':
            depth -= 1
            if depth < 0:
                return False
    return depth == 0


def contains_term(text, term):
    return re.search(r'(?<![A-Za-z])' + re.escape(term) + r'(?![A-Za-z])', text) is not None


def check_value(name, key, source, value, tag):
    errors = []
    if not isinstance(value, str) or value.strip() == '':
        return [f'{name}/{tag}: {key}: empty or not a string']
    if not balanced(value):
        return [f'{name}/{tag}: {key}: unbalanced braces']
    if simple_params(source) != simple_params(value):
        errors.append(f'{name}/{tag}: {key}: placeholders {simple_params(source)} became {simple_params(value)}')
    source_blocks = plural_blocks(source)
    target_blocks = plural_blocks(value)
    if source_blocks is None or target_blocks is None:
        return errors + [f'{name}/{tag}: {key}: broken plural block']
    if [variable for variable, _ in source_blocks] != [variable for variable, _ in target_blocks]:
        errors.append(f'{name}/{tag}: {key}: plural variables differ')
    for variable, selectors in target_blocks:
        present = {selector for selector in selectors if not selector.startswith('=')}
        if not PLURALS[tag] <= present:
            errors.append(f'{name}/{tag}: {key}: plural of {variable} has {sorted(present)}, needs {sorted(PLURALS[tag])}')
        if 'other' not in present:
            errors.append(f'{name}/{tag}: {key}: plural of {variable} has no other')
    for term in KEEP:
        if contains_term(source, term) and not contains_term(value, term):
            errors.append(f'{name}/{tag}: {key}: the term {term} was translated or dropped')
    if re.findall(r'<[^>]+>', source) != re.findall(r'<[^>]+>', value):
        errors.append(f'{name}/{tag}: {key}: markup differs')
    return errors


def check_catalogue(name, directory, source, tag):
    errors = []
    warnings = []
    path = directory / f'{tag}.json'
    try:
        target = load(path)
    except (OSError, ValueError) as error:
        return [f'{name}/{tag}: cannot read {path.relative_to(ROOT)}: {error}'], warnings
    if not isinstance(target, dict):
        return [f'{name}/{tag}: not a JSON object'], warnings
    extra = [key for key in target if key not in source]
    if extra:
        errors.append(f'{name}/{tag}: keys that English does not have: {extra[:5]} ({len(extra)})')
    present = [key for key in target if key in source]
    if present != [key for key in source if key in target]:
        errors.append(f'{name}/{tag}: key order differs from the English source')
    same = 0
    for key in present:
        errors.extend(check_value(name, key, source[key], target[key], tag))
        if target[key] == source[key] and len(source[key]) > 12 and ' ' in source[key]:
            same += 1
    missing = len(source) - len(present)
    if missing:
        warnings.append(f'{name}/{tag}: {missing} keys not translated yet, English is shown')
    if same > UNTRANSLATED_SHARE * len(source):
        warnings.append(f'{name}/{tag}: {same} of {len(source)} values equal the English source')
    return errors, warnings


def check_directory(name, directory, english_only=False):
    errors = []
    warnings = []
    try:
        source = load(directory / f'{SOURCE_TAG}.json')
    except (OSError, ValueError) as error:
        return [f'{name}: cannot read the English source: {error}'], warnings
    shipped = {path.stem for path in directory.glob('*.json') if path.stem != SOURCE_TAG}
    tags = sorted(shipped | set(PLURALS))
    for tag in tags:
        if tag not in PLURALS:
            errors.append(f'{name}: {tag}.json is not a known language tag')
            continue
        if tag not in shipped:
            if not english_only:
                errors.append(f'{name}: {tag}.json is missing')
            continue
        found, noted = check_catalogue(name, directory, source, tag)
        errors.extend(found)
        warnings.extend(noted)
    if english_only and not shipped:
        warnings.append(f'{name}: English only, other languages are not translated yet')
    return errors, warnings


def main():
    errors = []
    warnings = []
    for name, directory in CATALOGS.items():
        found, noted = check_directory(name, directory, name in ENGLISH_ONLY)
        errors.extend(found)
        warnings.extend(noted)
    for line in warnings:
        print('WARN', line)
    for line in errors:
        print('ERROR', line)
    print('OK' if not errors else f'FAILED: {len(errors)} errors')
    return 1 if errors else 0


if __name__ == '__main__':
    sys.exit(main())
