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

export function partyLabel(party: Party): string {
  return party.name ?? party.number;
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
