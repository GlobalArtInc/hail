import type { Party } from '../types';

const NUMBER = /^\+?[0-9*\-.() ]{1,32}$/;
const SIP_TARGET = /^sips?:[A-Za-z0-9\-_.!~*'()+]{1,64}@[A-Za-z0-9.-]+(:\d{1,5})?$/i;

export function dialable(target: Party): boolean {
  const text = target.number.trim();
  return NUMBER.test(text) || SIP_TARGET.test(text);
}
