import type { Account, PersonalAccountDetails, PersonalAccountDraft } from '../types';

const ADDRESS_PATTERN = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;

function addressOf(draft: PersonalAccountDraft): string | null {
  const address = `${draft.username.trim()}@${draft.domain.trim()}`;
  return ADDRESS_PATTERN.test(address) ? address : null;
}

function detailsOf(draft: PersonalAccountDraft): PersonalAccountDetails {
  return {
    displayName: draft.displayName,
    username: draft.username.trim(),
    authUser: draft.authUser,
    domain: draft.domain.trim(),
    port: draft.port,
    transport: draft.transport,
    encryption: draft.encryption,
  };
}

function labelOf(draft: PersonalAccountDraft): string {
  const label = draft.label?.trim() ?? '';
  return label === '' ? draft.domain.trim() : label;
}

export function createPersonal(
  id: string,
  draft: PersonalAccountDraft,
  nowMs: number,
): Account | null {
  const address = addressOf(draft);
  if (address === null || draft.password === '') {
    return null;
  }
  return {
    id,
    label: labelOf(draft),
    address,
    authUser: draft.authUser,
    kind: 'personal',
    status: 'registered',
    registrationFailure: null,
    serverLabel: draft.domain.trim(),
    transport: draft.transport,
    encryption: draft.encryption,
    registeredSinceMs: nowMs,
    ringEnabled: true,
    extension: null,
    proxy: null,
    manual: detailsOf(draft),
  };
}

export function updatePersonal(account: Account, draft: PersonalAccountDraft): Account | null {
  const address = addressOf(draft);
  if (address === null) {
    return null;
  }
  return {
    ...account,
    label: labelOf(draft),
    address,
    authUser: draft.authUser,
    serverLabel: draft.domain.trim(),
    transport: draft.transport,
    encryption: draft.encryption,
    manual: detailsOf(draft),
  };
}
