import type { Id } from '../api/contract';
import { useApi } from '../app/ApiProvider';

export type AvatarSrc = (id: Id, version: string | undefined) => string | undefined;

export function useAvatarSrc(): AvatarSrc {
  const api = useApi();
  return (id, version) => (version === undefined ? undefined : api.userAvatarUrl(id, version));
}
