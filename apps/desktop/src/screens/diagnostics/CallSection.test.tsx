import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { MARCUS, SALES_LINE_ID, makeCall } from '../../backend/mock/fixtures';
import type { MediaEncryption, ReportedCallStats, SignallingSecurity } from '../../backend/types';
import { createTranslate } from '../../i18n';
import type { Locale } from '../../i18n';
import { CallSection } from './CallSection';

const CHART = 'Packet loss and jitter over the last minute';
const FIGURES: ReportedCallStats = {
  codec: 'PCMA',
  packetsSent: 100,
  packetsReceived: 100,
  packetsLost: 0,
  lossPercent: 0,
  jitterMs: 10,
  rttMs: 40,
  mos: 4.3,
  path: 'direct',
  signalling: 'tls',
  mediaEncryption: 'dtls-srtp',
  localAddress: null,
  remoteAddress: null,
};

interface ShowOptions {
  readonly locale?: Locale;
  readonly loss?: readonly number[];
  readonly jitter?: readonly number[];
}

function show(stats: ReportedCallStats, options: ShowOptions = {}) {
  const locale = options.locale ?? 'en';
  return render(
    <CallSection
      call={makeCall('call-1', MARCUS, SALES_LINE_ID)}
      partyName="Marcus Chen"
      accountLabel="Sales line"
      stats={stats}
      lossSeries={options.loss ?? []}
      jitterSeries={options.jitter ?? []}
      t={createTranslate(locale)}
      locale={locale}
    />,
  );
}

function metric(label: string): HTMLElement | null {
  return screen.getByText(label).closest('.metric');
}

function rowValue(label: string): Element | null {
  return screen.getByText(label).nextElementSibling;
}

describe('call section limits', () => {
  it('marks quality, jitter and loss past their limits', () => {
    show({ ...FIGURES, mos: 3.2, jitterMs: 31, lossPercent: 3.1 });
    expect(metric('Estimated quality')).toHaveClass('warn');
    expect(metric('Jitter')).toHaveClass('warn');
    expect(metric('Packet loss')).toHaveClass('warn');
  });

  it('stays calm exactly at the limits', () => {
    show({ ...FIGURES, mos: 3.3, jitterMs: 30, lossPercent: 3 });
    expect(metric('Estimated quality')).not.toHaveClass('warn');
    expect(metric('Jitter')).not.toHaveClass('warn');
    expect(metric('Packet loss')).not.toHaveClass('warn');
    expect(screen.queryByText('Audio may break up')).not.toBeInTheDocument();
  });
});

describe('call section security labels', () => {
  it.each<[SignallingSecurity, MediaEncryption, string, string]>([
    ['unencrypted', 'none', 'Not encrypted', 'None'],
    ['tls', 'sdes-srtp', 'TLS', 'SRTP, keys exchanged in call setup'],
  ])(
    'names signalling %s and audio %s as the core reports them',
    (signalling, media, call, audio) => {
      show({ ...FIGURES, signalling, mediaEncryption: media });
      expect(rowValue('Call setup')).toHaveTextContent(new RegExp(`^${call}$`));
      expect(rowValue('Audio encryption')).toHaveTextContent(new RegExp(`^${audio}$`));
    },
  );
});

describe('call section formatting and chart', () => {
  it('writes the quality score with the separator of the language', () => {
    show({ ...FIGURES, mos: 3.1 }, { locale: 'de' });
    expect(screen.getByText('3,1')).toBeInTheDocument();
  });

  it('draws the chart only once two samples of each series exist', () => {
    const view = show(FIGURES, { loss: [1], jitter: [5] });
    expect(screen.queryByRole('img', { name: CHART })).not.toBeInTheDocument();
    view.unmount();
    show(FIGURES, { loss: [1, 2], jitter: [5, 6] });
    expect(screen.getByRole('img', { name: CHART })).toBeInTheDocument();
  });
});
