import type {
  DiagnosticsExportPayload,
  WireCallStats,
  WireDiagnostics,
  WireMediaEncryption,
  WireMediaPath,
  WireSignalling,
  WireTrace,
} from './contract';
import { count, fail, fields, flag, guarded, nullable, oneOf, real, text } from './parse';

const mediaPath = oneOf<WireMediaPath>(['direct', 'relayed']);
const signalling = oneOf<WireSignalling>(['tls', 'unencrypted']);
const mediaEncryption = oneOf<WireMediaEncryption>(['none', 'sdes_srtp', 'dtls_srtp']);

function trace(value: unknown): WireTrace {
  const source = fields(value);
  return { on: flag(source.on), expiresAtMs: nullable(count)(source.expiresAtMs) };
}

function callStats(value: unknown): WireCallStats {
  const source = fields(value);
  return {
    codec: nullable(text)(source.codec),
    packetsSent: nullable(count)(source.packetsSent),
    packetsReceived: nullable(count)(source.packetsReceived),
    packetsLost: nullable(count)(source.packetsLost),
    lossPercent: nullable(real)(source.lossPercent),
    jitterMs: nullable(real)(source.jitterMs),
    roundTripMs: nullable(real)(source.roundTripMs),
    estimatedMos: nullable(real)(source.estimatedMos),
    mediaPath: nullable(mediaPath)(source.mediaPath),
    signalling: nullable(signalling)(source.signalling),
    mediaEncryption: nullable(mediaEncryption)(source.mediaEncryption),
    localAddress: nullable(text)(source.localAddress),
    remoteAddress: nullable(text)(source.remoteAddress),
  };
}

function statsByCall(value: unknown): Readonly<Record<string, WireCallStats>> {
  return Object.fromEntries(
    Object.entries(fields(value)).map(([callId, stats]) => [callId, callStats(stats)]),
  );
}

export function diagnostics(value: unknown): WireDiagnostics {
  const source = fields(value);
  return { trace: trace(source.trace), stats: statsByCall(source.stats) };
}

function exportResult(value: unknown): DiagnosticsExportPayload {
  const source = fields(value);
  if (Object.keys(source).length !== 3) {
    fail();
  }
  return {
    fileName: text(source.fileName),
    bytes: count(source.bytes),
    logsTruncated: flag(source.logsTruncated),
  };
}

export function parseExportResult(value: unknown): DiagnosticsExportPayload | null {
  return guarded(exportResult, value);
}
