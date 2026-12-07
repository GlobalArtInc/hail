import { invoke } from '@tauri-apps/api/core';
import type {
  DiagnosticsExportStatus,
  DiagnosticsState,
  MediaEncryption,
  MediaPath,
  ReportedCallStats,
} from '../types';
import { DIAGNOSTICS_EXPORT_COMMAND, parseCommandError } from './contract';
import type {
  CommandErrorCode,
  WireCallStats,
  WireMediaEncryption,
  WireMediaPath,
} from './contract';
import { parseExportResult } from './wireDiagnostics';

export type ExportPatch = Partial<Pick<DiagnosticsState, 'exportStatus' | 'lastExport'>>;

const MEDIA_PATHS: Readonly<Record<WireMediaPath, MediaPath>> = {
  direct: 'direct',
  relayed: 'relay',
};

const MEDIA_ENCRYPTIONS: Readonly<Record<WireMediaEncryption, MediaEncryption>> = {
  none: 'none',
  sdes_srtp: 'sdes-srtp',
  dtls_srtp: 'dtls-srtp',
};

const EXPORT_ERRORS: Readonly<Partial<Record<CommandErrorCode, DiagnosticsExportStatus>>> = {
  cancelled: 'idle',
  busy: 'idle',
  already_exists: 'already-exists',
};

function reportedCall(wire: WireCallStats): ReportedCallStats {
  return {
    codec: wire.codec,
    packetsSent: wire.packetsSent,
    packetsReceived: wire.packetsReceived,
    packetsLost: wire.packetsLost,
    lossPercent: wire.lossPercent,
    jitterMs: wire.jitterMs,
    rttMs: wire.roundTripMs,
    mos: wire.estimatedMos,
    path: wire.mediaPath === null ? null : MEDIA_PATHS[wire.mediaPath],
    signalling: wire.signalling,
    mediaEncryption: wire.mediaEncryption === null ? null : MEDIA_ENCRYPTIONS[wire.mediaEncryption],
    localAddress: wire.localAddress,
    remoteAddress: wire.remoteAddress,
  };
}

export function reportedStats(
  stats: Readonly<Record<string, WireCallStats>>,
): Readonly<Record<string, ReportedCallStats>> {
  return Object.fromEntries(
    Object.entries(stats).map(([callId, wire]) => [callId, reportedCall(wire)]),
  );
}

export async function exportDiagnostics(): Promise<ExportPatch> {
  let answer: unknown;
  try {
    answer = await invoke<unknown>(DIAGNOSTICS_EXPORT_COMMAND);
  } catch (error) {
    const code = parseCommandError(error);
    return { exportStatus: (code === null ? undefined : EXPORT_ERRORS[code]) ?? 'failed' };
  }
  const saved = parseExportResult(answer);
  return saved === null ? { exportStatus: 'failed' } : { exportStatus: 'saved', lastExport: saved };
}
