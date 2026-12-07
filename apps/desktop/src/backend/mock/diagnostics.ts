import type {
  AppSnapshot,
  CallStats,
  DiagnosticsState,
  QualityLevel,
  ReportedCallStats,
} from '../types';

const SERIES_LENGTH = 60;
const RENEW_MINUTES: readonly number[] = [52, 31, 9];

interface Profile {
  readonly loss: number;
  readonly lossSpread: number;
  readonly jitter: number;
  readonly jitterSpread: number;
  readonly rtt: number;
  readonly mos: number;
}

const PROFILES: Readonly<Record<QualityLevel, Profile>> = {
  good: { loss: 0.4, lossSpread: 0.3, jitter: 6, jitterSpread: 3, rtt: 42, mos: 4.3 },
  fair: { loss: 1.8, lossSpread: 0.8, jitter: 18, jitterSpread: 6, rtt: 90, mos: 3.7 },
  poor: { loss: 6.2, lossSpread: 2, jitter: 48, jitterSpread: 12, rtt: 180, mos: 2.9 },
};

function noise(tick: number, salt: number): number {
  const raw = Math.sin(tick * 12.9898 + salt * 78.233) * 43758.5453;
  return raw - Math.floor(raw);
}

function sample(tick: number, base: number, spread: number, salt: number): number {
  return Math.max(0, base + (noise(tick, salt) - 0.5) * spread);
}

function series(tick: number, base: number, spread: number, salt: number): readonly number[] {
  const values: number[] = [];
  for (let offset = SERIES_LENGTH - 1; offset >= 0; offset -= 1) {
    values.push(sample(tick - offset, base, spread, salt));
  }
  return values;
}

function callStats(snapshot: AppSnapshot, tick: number): CallStats | null {
  const call = snapshot.calls.find((entry) => entry.id === snapshot.focusedCallId);
  if (call === undefined || call.phase === 'ringing') {
    return null;
  }
  const level = call.quality ?? 'good';
  const profile = PROFILES[level];
  const account = snapshot.accounts.find((entry) => entry.id === call.accountId);
  return {
    codec: 'Opus',
    rateKbps: 32,
    lossPercent: Math.round(sample(tick, profile.loss, profile.lossSpread, 1) * 10) / 10,
    jitterMs: Math.round(sample(tick, profile.jitter, profile.jitterSpread, 2)),
    rttMs: Math.round(sample(tick, profile.rtt, 6, 3)),
    mos: profile.mos,
    quality: level,
    path: 'direct',
    signallingHost: 'pbx.example.com:5061',
    localAddress: '192.0.2.24:52310 · Wi-Fi',
    publicAddress: '203.0.113.50:52310',
    remoteAddress: '198.51.100.7:14002',
    partyName: call.party.name ?? call.party.number,
    accountLabel: account?.label ?? '',
    elapsedSeconds: call.elapsedSeconds,
  };
}

function reported(stats: CallStats): ReportedCallStats {
  return {
    codec: stats.codec,
    packetsSent: null,
    packetsReceived: null,
    packetsLost: null,
    lossPercent: stats.lossPercent,
    jitterMs: stats.jitterMs,
    rttMs: stats.rttMs,
    mos: stats.mos,
    path: stats.path,
    signalling: 'tls',
    mediaEncryption: 'sdes-srtp',
    localAddress: stats.localAddress,
    remoteAddress: stats.remoteAddress,
  };
}

export function deriveDiagnostics(snapshot: AppSnapshot, tick: number): DiagnosticsState {
  const stats = callStats(snapshot, tick);
  const call = snapshot.calls.find((entry) => entry.id === snapshot.focusedCallId);
  const profile = PROFILES[call?.quality ?? 'good'];
  return {
    ...snapshot.diagnostics,
    call: stats,
    reported: stats === null || call === undefined ? {} : { [call.id]: reported(stats) },
    registrations: snapshot.accounts.map((account, index) => ({
      accountId: account.id,
      label: account.label,
      renewsInMinutes: RENEW_MINUTES[index % RENEW_MINUTES.length] ?? 30,
      registered: account.status === 'registered',
    })),
    lossSeries: stats === null ? [] : series(tick, profile.loss, profile.lossSpread, 1),
    jitterSeries: stats === null ? [] : series(tick, profile.jitter, profile.jitterSpread, 2),
  };
}
