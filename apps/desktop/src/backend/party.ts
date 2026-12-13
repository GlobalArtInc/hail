import type { Contact, Party } from './types';

export function partyFromContact(contact: Contact): Party {
  return {
    name: contact.name,
    number: contact.extension ?? contact.mobile ?? '',
    extension: contact.extension,
  };
}

export function partyFromNumber(number: string): Party {
  return { name: null, number: number.trim(), extension: null };
}

export function matchesQuery(contact: Contact, query: string): boolean {
  const needle = query.trim().toLocaleLowerCase();
  if (needle === '') {
    return true;
  }
  const haystack = [
    contact.name,
    contact.extension,
    contact.mobile,
    contact.email,
    contact.department,
  ]
    .filter((value): value is string => value !== null)
    .map((value) => value.toLocaleLowerCase());
  return haystack.some((value) => value.includes(needle));
}

const SIP_SCHEME = /^sips?:/i;

const ESCAPED_HASH = /%23/g;

function unescapeHash(text: string): string {
  return text.replace(ESCAPED_HASH, '#');
}

export function displayNumber(number: string): string {
  if (!SIP_SCHEME.test(number)) {
    return unescapeHash(number);
  }
  const address = number.replace(SIP_SCHEME, '');
  const at = address.lastIndexOf('@');
  const user = at === -1 ? '' : address.slice(0, at);
  return unescapeHash(user === '' ? address : user);
}

export function partyLabel(party: Party): string {
  return party.name ?? displayNumber(party.number);
}

export function partyTitle(party: Party): string {
  return party.name === null ? party.number : `${party.name} (${party.number})`;
}
