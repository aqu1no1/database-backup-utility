import {
  AppError,
  Artifact,
  BACKUP_STAGES,
  BackupResult,
  BackupUpdate,
  CAPABILITY_OPERATIONS,
  Connection,
  ConnectionTest,
  DATABASE_ENGINES,
  ERROR_CODES,
  EngineCapabilities,
  ErrorCode,
  HistoryItem,
  JOB_STATES,
  JobUpdate,
  OperationKind,
  OperationStatus,
  RESTORE_STAGES,
  RUN_STATUSES,
  RestoreResult,
  RestoreUpdate,
  Remote,
  RemoteBackup,
  RemoteBackups,
  Schedule,
  SUPPORT_LEVELS,
  ServerEngine,
  Settings,
  TIMER_STATES,
  TLS_MODES,
  TimerState,
  ToolRunner,
  Verification,
  WEEKDAYS,
} from '../backend/backend.models';

type Fields = Readonly<Record<string, unknown>>;

const KINDS: readonly OperationKind[] = ['backup', 'restore'];
const STATUSES: readonly OperationStatus[] = [
  'running',
  'verified',
  'completed',
  'failed',
  'cancelled',
];
const RUNNERS: readonly ToolRunner[] = ['native', 'docker'];
const SERVER_ENGINES = DATABASE_ENGINES.filter(
  (engine): engine is ServerEngine => engine !== 'sqlite',
);

function malformed(): AppError {
  return new AppError('internal');
}

function record(value: unknown): Fields {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) {
    throw malformed();
  }
  return value as Fields;
}

function list(value: unknown): readonly unknown[] {
  if (!Array.isArray(value)) {
    throw malformed();
  }
  return value;
}

function text(fields: Fields, key: string): string {
  const value = fields[key];
  if (typeof value !== 'string') {
    throw malformed();
  }
  return value;
}

function oneOf<T extends string>(fields: Fields, key: string, allowed: readonly T[]): T {
  const value = fields[key];
  if (typeof value !== 'string' || !(allowed as readonly string[]).includes(value)) {
    throw malformed();
  }
  return value as T;
}

function optionalText(fields: Fields, key: string): string | null {
  const value = fields[key];
  if (value === null) {
    return null;
  }
  return text(fields, key);
}

function flag(fields: Fields, key: string): boolean {
  const value = fields[key];
  if (typeof value !== 'boolean') {
    throw malformed();
  }
  return value;
}

function port(fields: Fields): number {
  const value = fields['port'];
  if (typeof value !== 'number' || !Number.isInteger(value) || value < 1 || value > 65535) {
    throw malformed();
  }
  return value;
}

export function parseHistory(value: unknown): readonly HistoryItem[] {
  return list(value).map((entry) => {
    const fields = record(entry);
    return {
      id: text(fields, 'id'),
      kind: oneOf(fields, 'kind', KINDS),
      engine: oneOf(fields, 'engine', DATABASE_ENGINES),
      source: text(fields, 'source'),
      destination: text(fields, 'destination'),
      startedAt: text(fields, 'startedAt'),
      status: oneOf(fields, 'status', STATUSES),
      errorCode: fields['errorCode'] === null ? null : oneOf(fields, 'errorCode', ERROR_CODES),
    };
  });
}

export function parseConnection(value: unknown): Connection {
  const fields = record(value);
  if (fields['engine'] === 'sqlite') {
    return { name: text(fields, 'name'), engine: 'sqlite', path: text(fields, 'path') };
  }
  return {
    name: text(fields, 'name'),
    engine: oneOf(fields, 'engine', SERVER_ENGINES),
    host: text(fields, 'host'),
    port: port(fields),
    database: text(fields, 'database'),
    user: text(fields, 'user'),
    tls: oneOf(fields, 'tls', TLS_MODES),
    authDatabase: optionalText(fields, 'authDatabase'),
    validated: flag(fields, 'validated'),
  };
}

export function parseConnections(value: unknown): readonly Connection[] {
  return list(value).map(parseConnection);
}

export function parseConnectionTest(value: unknown): ConnectionTest {
  const fields = record(value);
  return {
    serverVersion: text(fields, 'serverVersion'),
    tools: text(fields, 'tools'),
    toolVersion: text(fields, 'toolVersion'),
    runner: oneOf(fields, 'runner', RUNNERS),
  };
}

export function parseCapabilities(value: unknown): readonly EngineCapabilities[] {
  return list(value).map((entry) => {
    const fields = record(entry);
    return {
      engine: oneOf(fields, 'engine', DATABASE_ENGINES),
      capabilities: list(fields['capabilities']).map((item) => {
        const capability = record(item);
        return {
          operation: oneOf(capability, 'operation', CAPABILITY_OPERATIONS),
          support: oneOf(capability, 'support', SUPPORT_LEVELS),
        };
      }),
    };
  });
}

function count(fields: Fields, key: string): number {
  const value = fields[key];
  if (typeof value !== 'number' || !Number.isInteger(value) || value < 0) {
    throw malformed();
  }
  return value;
}

function optionalCount(fields: Fields, key: string): number | null {
  return fields[key] === null ? null : count(fields, key);
}

export function parseBackupResult(value: unknown): BackupResult {
  const fields = record(value);
  return {
    id: text(fields, 'id'),
    file: text(fields, 'file'),
    sizeBytes: count(fields, 'sizeBytes'),
    sha256: text(fields, 'sha256'),
    compressed: flag(fields, 'compressed'),
    encrypted: flag(fields, 'encrypted'),
  };
}

function parseJob(fields: Fields): JobUpdate {
  return { kind: 'job', id: text(fields, 'id'), state: oneOf(fields, 'state', JOB_STATES) };
}

export function parseBackupEvent(value: unknown): BackupUpdate {
  const fields = record(value);
  if (fields['kind'] === 'job') {
    return parseJob(fields);
  }
  if (fields['kind'] === 'bytes') {
    return { kind: 'bytes', written: count(fields, 'written') };
  }
  if (fields['kind'] === 'stage') {
    return { kind: 'stage', stage: oneOf(fields, 'stage', BACKUP_STAGES) };
  }
  throw malformed();
}

export function parseRestoreResult(value: unknown): RestoreResult {
  const fields = record(value);
  return {
    id: text(fields, 'id'),
    target: text(fields, 'target'),
    previous: optionalText(fields, 'previous'),
    objects: count(fields, 'objects'),
    toolVersion: optionalText(fields, 'toolVersion'),
    durationMs: count(fields, 'durationMs'),
  };
}

export function parseRestoreEvent(value: unknown): RestoreUpdate {
  const fields = record(value);
  if (fields['kind'] === 'job') {
    return parseJob(fields);
  }
  if (fields['kind'] === 'stage') {
    return { kind: 'stage', stage: oneOf(fields, 'stage', RESTORE_STAGES) };
  }
  throw malformed();
}

export function parseArtifacts(value: unknown): readonly Artifact[] {
  return list(value).map((entry) => {
    const fields = record(entry);
    return {
      id: text(fields, 'id'),
      startedAt: text(fields, 'startedAt'),
      status: oneOf(fields, 'status', STATUSES),
      file: optionalText(fields, 'file'),
      sizeBytes: optionalCount(fields, 'sizeBytes'),
      compressed: flag(fields, 'compressed'),
      encrypted: flag(fields, 'encrypted'),
      errorCode: fields['errorCode'] === null ? null : oneOf(fields, 'errorCode', ERROR_CODES),
    };
  });
}

export function parseVerification(value: unknown): Verification {
  const fields = record(value);
  return {
    id: text(fields, 'id'),
    file: text(fields, 'file'),
    sha256: text(fields, 'sha256'),
    checksumVerified: flag(fields, 'checksumVerified'),
    objects: count(fields, 'objects'),
    tables: count(fields, 'tables'),
    compressed: flag(fields, 'compressed'),
    encrypted: flag(fields, 'encrypted'),
    manifestVersion: optionalCount(fields, 'manifestVersion'),
    createdAt: optionalText(fields, 'createdAt'),
  };
}

export function parseFlag(value: unknown): boolean {
  if (typeof value !== 'boolean') {
    throw malformed();
  }
  return value;
}

export function parseText(value: unknown): string {
  if (typeof value !== 'string') {
    throw malformed();
  }
  return value;
}

export function parseTexts(value: unknown): readonly string[] {
  return list(value).map(parseText);
}

export function parseTimerState(value: unknown): TimerState {
  return oneOf({ state: value }, 'state', TIMER_STATES);
}

export function parseNothing(value: unknown): void {
  if (value !== null && value !== undefined) {
    throw malformed();
  }
}

export function parseChosenFile(value: unknown): string | null {
  if (value === null || typeof value === 'string') {
    return value;
  }
  throw malformed();
}

export function parseRemotes(value: unknown): readonly Remote[] {
  return list(value).map((entry) => {
    const fields = record(entry);
    return {
      name: text(fields, 'name'),
      bucket: text(fields, 'bucket'),
      region: text(fields, 'region'),
      prefix: text(fields, 'prefix'),
      endpoint: optionalText(fields, 'endpoint'),
    };
  });
}

export function parseRemoteBackupList(value: unknown): readonly RemoteBackup[] {
  return list(value).map((entry) => {
    const fields = record(entry);
    return {
      name: text(fields, 'name'),
      engine: oneOf(fields, 'engine', DATABASE_ENGINES),
      database: text(fields, 'database'),
      host: optionalText(fields, 'host'),
      createdAt: text(fields, 'createdAt'),
      sizeBytes: count(fields, 'sizeBytes'),
    };
  });
}

export function parseRemoteBackups(value: unknown): RemoteBackups {
  const fields = record(value);
  return {
    backups: parseRemoteBackupList(fields['backups']),
    ignored: count(fields, 'ignored'),
  };
}

export function parseSchedules(value: unknown): readonly Schedule[] {
  return list(value).map((entry) => {
    const fields = record(entry);
    const last = fields['lastRun'] === null ? null : record(fields['lastRun']);
    return {
      name: text(fields, 'name'),
      connection: text(fields, 'connection'),
      time: text(fields, 'time'),
      days: list(fields['days']).map((day) => oneOf({ day }, 'day', WEEKDAYS)),
      timezone: text(fields, 'timezone'),
      remote: optionalText(fields, 'remote'),
      enabled: flag(fields, 'enabled'),
      nextRunAt: text(fields, 'nextRunAt'),
      lastRun: last && {
        status: oneOf(last, 'status', RUN_STATUSES),
        at: text(last, 'at'),
        errorCode: optionalText(last, 'errorCode'),
      },
    };
  });
}

export function parseSettings(value: unknown): Settings {
  const fields = record(value);
  return {
    runner: oneOf(fields, 'runner', RUNNERS),
    backupDirectory: text(fields, 'backupDirectory'),
  };
}

function textParams(value: unknown): Readonly<Record<string, string>> {
  if (typeof value !== 'object' || value === null) {
    return {};
  }
  return Object.fromEntries(
    Object.entries(value).filter(
      (entry): entry is [string, string] => typeof entry[1] === 'string',
    ),
  );
}

export function toAppError(error: unknown): AppError {
  if (error instanceof AppError) {
    return error;
  }
  if (typeof error === 'object' && error !== null) {
    const { code, params } = error as Fields;
    if (typeof code === 'string' && (ERROR_CODES as readonly string[]).includes(code)) {
      return new AppError(code as ErrorCode, textParams(params));
    }
  }
  return new AppError('internal');
}
