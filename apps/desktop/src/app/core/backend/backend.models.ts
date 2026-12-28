export const DATABASE_ENGINES = ['postgresql', 'mysql', 'mariadb', 'mongodb', 'sqlite'] as const;
export type DatabaseEngine = (typeof DATABASE_ENGINES)[number];

export const ENGINE_LABELS: Record<DatabaseEngine, string> = {
  postgresql: 'PostgreSQL',
  mysql: 'MySQL',
  mariadb: 'MariaDB',
  mongodb: 'MongoDB',
  sqlite: 'SQLite',
};

export const ERROR_CODES = [
  'auth_failed',
  'database_not_found',
  'unreachable',
  'tls_failed',
  'tool_unavailable',
  'engine_mismatch',
  'backup_failed',
  'cancelled',
  'backup_missing',
  'backup_corrupted',
  'checksum_missing',
  'backup_incompatible',
  'age_key_mismatch',
  'restore_failed',
  'invalid_input',
  'confirmation_required',
  'keychain_unavailable',
  'remote_failed',
  'internal',
] as const;
export type ErrorCode = (typeof ERROR_CODES)[number];

export class AppError extends Error {
  constructor(
    readonly code: ErrorCode,
    readonly params: Readonly<Record<string, string>> = {},
  ) {
    super(code);
    this.name = 'AppError';
  }
}

export type ServerEngine = Exclude<DatabaseEngine, 'sqlite'>;

export const TLS_MODES = ['auto', 'disable', 'verify-full'] as const;
export type TlsMode = (typeof TLS_MODES)[number];

export const DEFAULT_PORTS: Record<ServerEngine, number> = {
  postgresql: 5432,
  mysql: 3306,
  mariadb: 3306,
  mongodb: 27017,
};

export const DEFAULT_AUTH_DATABASE = 'admin';

export interface ServerConnection {
  readonly name: string;
  readonly engine: ServerEngine;
  readonly host: string;
  readonly port: number;
  readonly database: string;
  readonly user: string;
  readonly tls: TlsMode;
  readonly authDatabase: string | null;
  readonly validated: boolean;
}

export interface SqliteConnection {
  readonly name: string;
  readonly engine: 'sqlite';
  readonly path: string;
}

export type Connection = ServerConnection | SqliteConnection;

export interface NewServerConnection {
  readonly name: string;
  readonly engine: ServerEngine;
  readonly host: string;
  readonly port: number;
  readonly database: string;
  readonly user: string;
  readonly tls: TlsMode;
  readonly authDatabase: string | null;
  readonly password: string;
  readonly test: boolean;
}

export interface NewSqliteConnection {
  readonly name: string;
  readonly engine: 'sqlite';
  readonly path: string;
  readonly test: false;
}

export type NewConnection = NewServerConnection | NewSqliteConnection;

export interface ConnectionTest {
  readonly serverVersion: string;
  readonly tools: string;
  readonly toolVersion: string;
  readonly runner: ToolRunner;
}

export const CAPABILITY_OPERATIONS = [
  'connection_test',
  'full_backup',
  'verify',
  'restore',
  'restore_overwrite',
  'selective_restore',
  'incremental_backup',
  'differential_backup',
  'point_in_time_recovery',
  'compression',
  'encryption',
  'docker_runner',
] as const;
export type CapabilityOperation = (typeof CAPABILITY_OPERATIONS)[number];

export const SUPPORT_LEVELS = ['supported', 'planned', 'unsupported'] as const;
export type SupportLevel = (typeof SUPPORT_LEVELS)[number];

export interface Capability {
  readonly operation: CapabilityOperation;
  readonly support: SupportLevel;
}

export const JOB_STATES = ['queued', 'running'] as const;
export type JobState = (typeof JOB_STATES)[number];

export interface JobUpdate {
  readonly kind: 'job';
  readonly id: string;
  readonly state: JobState;
}

export const BACKUP_STAGES = [
  'connection_validated',
  'dump',
  'compression',
  'encryption',
  'checksum',
  'published',
] as const;
export type BackupStage = (typeof BACKUP_STAGES)[number];

export interface BackupRequest {
  readonly connection: string;
  readonly compress: boolean;
  readonly recipients: readonly string[];
  readonly recipientsFile: string | null;
}

export interface BackupResult {
  readonly id: string;
  readonly file: string;
  readonly sizeBytes: number;
  readonly sha256: string;
  readonly compressed: boolean;
  readonly encrypted: boolean;
}

export type BackupUpdate =
  | JobUpdate
  | { readonly kind: 'stage'; readonly stage: BackupStage }
  | { readonly kind: 'bytes'; readonly written: number }
  | { readonly kind: 'done'; readonly result: BackupResult };

export interface Artifact {
  readonly id: string;
  readonly startedAt: string;
  readonly status: OperationStatus;
  readonly file: string | null;
  readonly sizeBytes: number | null;
  readonly compressed: boolean;
  readonly encrypted: boolean;
  readonly errorCode: ErrorCode | null;
}

export interface Verification {
  readonly id: string;
  readonly file: string;
  readonly sha256: string;
  readonly checksumVerified: boolean;
  readonly objects: number;
  readonly tables: number;
  readonly compressed: boolean;
  readonly encrypted: boolean;
  readonly manifestVersion: number | null;
  readonly createdAt: string | null;
}

export const RESTORE_STAGES = ['opening', 'preparing', 'restoring'] as const;
export type RestoreStage = (typeof RESTORE_STAGES)[number];

export type RestoreDestination =
  | { readonly kind: 'separate'; readonly target: string }
  | { readonly kind: 'overwrite'; readonly confirmation: string };

export interface RestoreRequest {
  readonly connection: string;
  readonly backup: string;
  readonly identity: string | null;
  readonly destination: RestoreDestination;
}

export interface RestoreResult {
  readonly id: string;
  readonly target: string;
  readonly previous: string | null;
  readonly objects: number;
  readonly toolVersion: string | null;
  readonly durationMs: number;
}

export type RestoreUpdate =
  | JobUpdate
  | { readonly kind: 'stage'; readonly stage: RestoreStage }
  | { readonly kind: 'done'; readonly result: RestoreResult };

export interface EngineCapabilities {
  readonly engine: DatabaseEngine;
  readonly capabilities: readonly Capability[];
}

export type OperationKind = 'backup' | 'restore';
export type OperationStatus = 'running' | 'verified' | 'completed' | 'failed' | 'cancelled';

export interface HistoryItem {
  readonly id: string;
  readonly kind: OperationKind;
  readonly engine: DatabaseEngine;
  readonly source: string;
  readonly destination: string;
  readonly startedAt: string;
  readonly status: OperationStatus;
  readonly errorCode: ErrorCode | null;
}

export const WEEKDAYS = ['mon', 'tue', 'wed', 'thu', 'fri', 'sat', 'sun'] as const;
export type Weekday = (typeof WEEKDAYS)[number];

export const RUN_STATUSES = ['queued', 'running', 'succeeded', 'failed', 'canceled'] as const;
export type RunStatus = (typeof RUN_STATUSES)[number];

export interface ScheduleRun {
  readonly status: RunStatus;
  readonly at: string;
  readonly errorCode: string | null;
}

export interface Schedule {
  readonly name: string;
  readonly connection: string;
  readonly time: string;
  readonly days: readonly Weekday[];
  readonly timezone: string;
  readonly remote: string | null;
  readonly enabled: boolean;
  readonly nextRunAt: string;
  readonly lastRun: ScheduleRun | null;
}

export const TIMER_STATES = ['installed', 'available', 'missing_cli', 'unsupported'] as const;
export type TimerState = (typeof TIMER_STATES)[number];

export interface NewSchedule {
  readonly name: string;
  readonly connection: string;
  readonly time: string;
  readonly days: readonly Weekday[];
  readonly compress: boolean;
  readonly recipientsFile: string | null;
  readonly remote: string | null;
}

export interface Remote {
  readonly name: string;
  readonly bucket: string;
  readonly region: string;
  readonly prefix: string;
  readonly endpoint: string | null;
}

export interface NewRemote extends Remote {
  readonly accessKeyId: string;
  readonly secretAccessKey: string;
  readonly test: boolean;
}

export interface RemoteBackup {
  readonly name: string;
  readonly engine: DatabaseEngine;
  readonly database: string;
  readonly host: string | null;
  readonly createdAt: string;
  readonly sizeBytes: number;
}

export interface RemoteBackups {
  readonly backups: readonly RemoteBackup[];
  readonly ignored: number;
}

export interface Retention {
  readonly keepLast: number;
  readonly olderThanDays: number | null;
}

export type ToolRunner = 'native' | 'docker';

export interface Settings {
  readonly runner: ToolRunner;
  readonly backupDirectory: string;
}
