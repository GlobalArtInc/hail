import { t } from './i18n';

export function platformLabel(platform: string): string {
  switch (platform) {
    case 'macos':
      return t('console.devices.platform.macos');
    case 'ios':
      return t('console.devices.platform.ios');
    case 'android':
      return t('console.devices.platform.android');
    case 'windows':
      return t('console.devices.platform.windows');
    case 'linux':
      return t('console.devices.platform.linux');
    default:
      return t('console.devices.platform.unknown');
  }
}
