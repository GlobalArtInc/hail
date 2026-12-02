import { useApi } from '../app/ApiProvider';
import { DEFAULT_MIN_PASSWORD_LENGTH, passwordMinLength } from '../validation/rules';
import { useResource } from './useResource';

export function usePasswordMinLength(): number {
  const api = useApi();
  const methods = useResource('password-min-length', () => api.listAuthMethods());
  return methods.data === null
    ? DEFAULT_MIN_PASSWORD_LENGTH
    : passwordMinLength(methods.data.items);
}
