import { Injectable } from '@angular/core';
import {
  Observable,
  Subject,
  concat,
  concatMap,
  defer,
  filter,
  finalize,
  from,
  map,
  of,
  switchMap,
  take,
  throwError,
  timer,
} from 'rxjs';
import { Backend } from './backend';
import {
  AppError,
  Artifact,
  BackupRequest,
  BackupUpdate,
  Connection,
  ConnectionTest,
  EngineCapabilities,
  ErrorCode,
  HistoryItem,
  NewConnection,
  NewRemote,
  NewSchedule,
  Remote,
  RemoteBackup,
  RemoteBackups,
  RestoreRequest,
  RestoreUpdate,
  Retention,
  Schedule,
  Settings,
  TimerState,
  Verification,
} from './backend.models';
import {
  MOCK_ARTIFACTS,
  MOCK_CAPABILITIES,
  MOCK_CONNECTIONS,
  MOCK_HISTORY,
  MOCK_KEY_FILE,
  MOCK_PUBLIC_KEY,
  MOCK_REMOTE_BACKUPS,
  MOCK_REMOTES,
  MOCK_SCHEDULES,
  MOCK_SETTINGS,
  MOCK_SQLITE_FILE,
  mockConnectionTest,
  mockVerification,
} from './mock-data';

const LATENCY_MS = 250;

@Injectable()
export class MockBackend implements Backend {
  latencyMs = LATENCY_MS;
  connections: readonly Connection[] = MOCK_CONNECTIONS;
  history: readonly HistoryItem[] = MOCK_HISTORY;
  schedules: readonly Schedule[] = MOCK_SCHEDULES;
  timer: TimerState = 'available';
  remotes: readonly Remote[] = MOCK_REMOTES;
  remoteBackups: readonly RemoteBackup[] = MOCK_REMOTE_BACKUPS;
  pauseTransfers = false;
  readonly downloads: { readonly backup: string; readonly connection: string }[] = [];
  readonly uploads: { readonly remote: string; readonly backup: string }[] = [];
  artifacts: Record<string, readonly Artifact[]> = { ...MOCK_ARTIFACTS };
  pauseBackups = false;
  queueBackups = false;
  readonly backups: BackupRequest[] = [];

  pauseRestores = false;
  queueRestores = false;
  readonly restores: RestoreRequest[] = [];

  private readonly transferGate = new Subject<string>();
  private readonly restoreGate = new Subject<'cancel'>();
  private restoreJob: string | null = null;
  private readonly backupGate = new Subject<'resume' | 'cancel'>();
  private backupJob: string | null = null;

  private settings = MOCK_SETTINGS;
  private readonly failures = new Map<keyof Backend, ErrorCode>();

  failWith(method: keyof Backend, code: ErrorCode): void {
    this.failures.set(method, code);
  }

  recover(method: keyof Backend): void {
    this.failures.delete(method);
  }

  listConnections(): Observable<readonly Connection[]> {
    return this.respond('listConnections', () => this.connections);
  }

  addConnection(connection: NewConnection): Observable<Connection> {
    return this.respond('addConnection', () => {
      if (this.connections.some(({ name }) => name === connection.name)) {
        throw new AppError('invalid_input', { field: 'name', reason: 'exists' });
      }
      const saved: Connection =
        connection.engine === 'sqlite'
          ? { name: connection.name, engine: 'sqlite', path: connection.path }
          : {
              name: connection.name,
              engine: connection.engine,
              host: connection.host,
              port: connection.port,
              database: connection.database,
              user: connection.user,
              tls: connection.tls,
              authDatabase: connection.authDatabase,
              validated: connection.test,
            };
      this.connections = [...this.connections, saved];
      return saved;
    });
  }

  testConnection(name: string): Observable<ConnectionTest> {
    return this.respond('testConnection', () => {
      const connection = this.connections.find((candidate) => candidate.name === name);
      if (!connection || connection.engine === 'sqlite') {
        throw new AppError('invalid_input', { field: 'name' });
      }
      return mockConnectionTest(connection.engine);
    });
  }

  removeConnection(name: string): Observable<void> {
    return this.respond('removeConnection', () => {
      this.connections = this.connections.filter((connection) => connection.name !== name);
    });
  }

  listCapabilities(): Observable<readonly EngineCapabilities[]> {
    return this.respond('listCapabilities', () => MOCK_CAPABILITIES);
  }

  chooseFile(): Observable<string | null> {
    return this.respond('chooseFile', () => MOCK_SQLITE_FILE);
  }

  chooseSaveFile(): Observable<string | null> {
    return this.respond('chooseSaveFile', () => MOCK_KEY_FILE);
  }

  listArtifacts(connection: string): Observable<readonly Artifact[]> {
    return this.respond('listArtifacts', () => this.artifacts[connection] ?? []);
  }

  startBackup(request: BackupRequest): Observable<BackupUpdate> {
    return defer(() => {
      this.backups.push(request);
      const job = `job_BKP${this.backups.length}`;
      this.backupJob = job;
      const code = this.failures.get('startBackup');
      const connection = this.connections.find(({ name }) => name === request.connection);
      const encrypted = request.recipients.length > 0 || request.recipientsFile !== null;
      const compressed = request.compress && connection?.engine !== 'postgresql';
      const started: BackupUpdate[] = [
        { kind: 'job', id: job, state: 'running' },
        { kind: 'stage', stage: 'connection_validated' },
        { kind: 'stage', stage: 'dump' },
        { kind: 'bytes', written: 1_048_576 },
      ];
      const head: BackupUpdate[] = [
        { kind: 'job', id: job, state: 'queued' },
        ...(this.queueBackups ? [] : started),
      ];
      const tail: BackupUpdate[] = [
        { kind: 'bytes', written: 52_428_800 },
        ...(compressed ? [{ kind: 'stage', stage: 'compression' } as const] : []),
        ...(encrypted ? [{ kind: 'stage', stage: 'encryption' } as const] : []),
        { kind: 'stage', stage: 'checksum' },
        { kind: 'stage', stage: 'published' },
      ];
      const artifact: Artifact = {
        id: `bkp_MOCK${this.backups.length}`,
        startedAt: new Date().toISOString(),
        status: 'verified',
        file: `/home/user/backups/${request.connection}/backup.dump`,
        sizeBytes: 52_428_800,
        compressed,
        encrypted,
        errorCode: null,
      };
      const gate = this.pauseBackups || this.queueBackups
        ? this.backupGate.pipe(
            take(1),
            switchMap((signal) =>
              signal === 'cancel' ? throwError(() => new AppError('cancelled')) : of(null),
            ),
          )
        : of(null);
      const finish = defer(() => {
        if (code) {
          return throwError(() => new AppError(code));
        }
        this.artifacts = {
          ...this.artifacts,
          [request.connection]: [artifact, ...(this.artifacts[request.connection] ?? [])],
        };
        return from([
          ...(this.queueBackups ? started : []),
          ...tail,
          {
            kind: 'done',
            result: {
              id: artifact.id,
              file: artifact.file ?? '',
              sizeBytes: artifact.sizeBytes ?? 0,
              sha256: 'b'.repeat(64),
              compressed,
              encrypted,
            },
          } as const,
        ]);
      });
      return concat(from(head), gate.pipe(concatMap(() => finish))).pipe(
        concatMap((update) =>
          this.latencyMs > 0 ? timer(this.latencyMs).pipe(map(() => update)) : of(update),
        ),
        finalize(() => (this.backupJob = null)),
      );
    });
  }

  resumeBackup(): void {
    this.backupGate.next('resume');
  }

  cancelBackup(job: string): Observable<boolean> {
    return this.respond('cancelBackup', () => {
      if (this.backupJob !== job) {
        return false;
      }
      this.backupGate.next('cancel');
      return true;
    });
  }

  verifyBackup(id: string, identity: string | null): Observable<Verification> {
    return this.respond('verifyBackup', () => {
      const artifact = Object.values(this.artifacts)
        .flat()
        .find((candidate) => candidate.id === id);
      if (!artifact || !artifact.file) {
        throw new AppError('backup_missing');
      }
      if (artifact.encrypted && !identity) {
        throw new AppError('invalid_input', { field: 'identity' });
      }
      return mockVerification(artifact);
    });
  }

  checkRestore(
    connection: string,
    backup: string,
    identity: string | null,
  ): Observable<Verification> {
    return this.respond('checkRestore', () => {
      const artifact = this.artifacts[connection]?.find(({ id }) => id === backup);
      if (!artifact?.file) {
        throw new AppError('backup_missing');
      }
      if (artifact.encrypted && !identity) {
        throw new AppError('invalid_input', { field: 'identity' });
      }
      return mockVerification(artifact);
    });
  }

  startRestore(request: RestoreRequest): Observable<RestoreUpdate> {
    return defer(() => {
      this.restores.push(request);
      const job = `job_RST${this.restores.length}`;
      this.restoreJob = job;
      const code = this.failures.get('startRestore');
      const connection = this.connections.find(({ name }) => name === request.connection);
      const origin =
        connection?.engine === 'sqlite' ? connection.path : (connection?.database ?? '');
      const { destination } = request;
      const overwrite = destination.kind === 'overwrite';
      const target = overwrite ? origin : destination.target;
      const failure = code
        ? new AppError(code)
        : !overwrite && target === origin
          ? new AppError('invalid_input', { field: 'target', reason: 'exists' })
          : null;
      const previous =
        connection?.engine === 'sqlite'
          ? `${origin}.previous-20261020T181000Z`
          : connection?.engine === 'postgresql'
            ? `${origin}__previous_20261020T181000Z`
            : `/backups/${request.connection}/${origin}-20261020T181000Z`;
      const started: RestoreUpdate[] = [
        { kind: 'job', id: job, state: 'running' },
        { kind: 'stage', stage: 'opening' },
        { kind: 'stage', stage: 'preparing' },
        { kind: 'stage', stage: 'restoring' },
      ];
      const head: RestoreUpdate[] = [
        { kind: 'job', id: job, state: 'queued' },
        ...(this.queueRestores ? [] : started),
      ];
      const done: RestoreUpdate = {
        kind: 'done',
        result: {
          id: `rst_MOCK${this.restores.length}`,
          target,
          previous: overwrite ? previous : null,
          objects: 42,
          toolVersion: connection?.engine === 'sqlite' ? null : '16.4',
          durationMs: 8_400,
        },
      };
      const finish: Observable<RestoreUpdate> = this.pauseRestores || this.queueRestores
        ? this.restoreGate.pipe(
            take(1),
            switchMap(() => throwError(() => new AppError('cancelled'))),
          )
        : failure
          ? throwError(() => failure)
          : of(done);
      return concat(from(head), finish).pipe(
        concatMap((update) =>
          this.latencyMs > 0 ? timer(this.latencyMs).pipe(map(() => update)) : of(update),
        ),
        finalize(() => (this.restoreJob = null)),
      );
    });
  }

  cancelRestore(job: string): Observable<boolean> {
    return this.respond('cancelRestore', () => {
      if (this.restoreJob !== job) {
        return false;
      }
      this.restoreGate.next('cancel');
      return true;
    });
  }

  generateKey(path: string): Observable<string> {
    return this.respond('generateKey', () => {
      if (!path.startsWith('/')) {
        throw new AppError('invalid_input', { field: 'path' });
      }
      return MOCK_PUBLIC_KEY;
    });
  }

  publicKeys(path: string): Observable<readonly string[]> {
    return this.respond('publicKeys', () => {
      if (!path.startsWith('/')) {
        throw new AppError('invalid_input', { field: 'path' });
      }
      return [MOCK_PUBLIC_KEY];
    });
  }

  listHistory(): Observable<readonly HistoryItem[]> {
    return this.respond('listHistory', () => this.history);
  }

  listSchedules(): Observable<readonly Schedule[]> {
    return this.respond('listSchedules', () => this.schedules);
  }

  setScheduleEnabled(name: string, enabled: boolean): Observable<readonly Schedule[]> {
    return this.respond('setScheduleEnabled', () => {
      this.schedules = this.schedules.map((schedule) =>
        schedule.name === name ? { ...schedule, enabled } : schedule,
      );
      return this.schedules;
    });
  }

  addSchedule(schedule: NewSchedule): Observable<readonly Schedule[]> {
    return this.respond('addSchedule', () => {
      if (this.schedules.some(({ name }) => name === schedule.name)) {
        throw new AppError('invalid_input', { field: 'name', reason: 'exists' });
      }
      this.schedules = [
        ...this.schedules,
        {
          name: schedule.name,
          connection: schedule.connection,
          time: schedule.time,
          days: schedule.days,
          timezone: 'America/Sao_Paulo',
          remote: schedule.remote,
          enabled: true,
          nextRunAt: '2026-10-21T02:30:00-03:00',
          lastRun: null,
        },
      ];
      return this.schedules;
    });
  }

  removeSchedule(name: string): Observable<readonly Schedule[]> {
    return this.respond('removeSchedule', () => {
      this.schedules = this.schedules.filter((schedule) => schedule.name !== name);
      return this.schedules;
    });
  }

  getTimer(): Observable<TimerState> {
    return this.respond('getTimer', () => this.timer);
  }

  setTimer(enabled: boolean): Observable<TimerState> {
    return this.respond('setTimer', () => {
      this.timer = enabled ? 'installed' : 'available';
      return this.timer;
    });
  }

  listRemotes(): Observable<readonly Remote[]> {
    return this.respond('listRemotes', () => this.remotes);
  }

  addRemote(remote: NewRemote): Observable<readonly Remote[]> {
    return this.respond('addRemote', () => {
      if (this.remotes.some(({ name }) => name === remote.name)) {
        throw new AppError('invalid_input', { field: 'name', reason: 'exists' });
      }
      const { name, bucket, region, prefix, endpoint } = remote;
      this.remotes = [...this.remotes, { name, bucket, region, prefix, endpoint }];
      return this.remotes;
    });
  }

  testRemote(name: string): Observable<void> {
    return this.respond('testRemote', () => {
      if (!this.remotes.some((remote) => remote.name === name)) {
        throw new AppError('invalid_input');
      }
    });
  }

  removeRemote(name: string): Observable<readonly Remote[]> {
    return this.respond('removeRemote', () => {
      if (this.schedules.some(({ remote }) => remote === name)) {
        throw new AppError('invalid_input', { field: 'name', reason: 'in_use' });
      }
      this.remotes = this.remotes.filter((remote) => remote.name !== name);
      return this.remotes;
    });
  }

  uploadBackup(remote: string, backup: string, transfer: string): Observable<void> {
    return this.transfer('uploadBackup', transfer, () => {
      if (this.uploads.some((sent) => sent.remote === remote && sent.backup === backup)) {
        throw new AppError('invalid_input', { field: 'backup', reason: 'exists' });
      }
      this.uploads.push({ remote, backup });
    });
  }

  listRemoteBackups(remote: string): Observable<RemoteBackups> {
    return this.respond('listRemoteBackups', () => {
      if (!this.remotes.some(({ name }) => name === remote)) {
        throw new AppError('invalid_input');
      }
      return { backups: this.remoteBackups, ignored: 0 };
    });
  }

  downloadBackup(
    remote: string,
    backup: string,
    connection: string,
    transfer: string,
  ): Observable<string> {
    return this.transfer('downloadBackup', transfer, () => {
      if (this.downloads.some((sent) => sent.backup === backup)) {
        throw new AppError('invalid_input', { field: 'backup', reason: 'exists' });
      }
      this.downloads.push({ backup, connection });
      return `${remote}_${this.downloads.length}`;
    });
  }

  cancelTransfer(transfer: string): Observable<boolean> {
    return this.respond('cancelTransfer', () => {
      this.transferGate.next(transfer);
      return true;
    });
  }

  planPrune(_remote: string, retention: Retention): Observable<readonly RemoteBackup[]> {
    return this.respond('planPrune', () => this.remoteBackups.slice(retention.keepLast));
  }

  pruneRemote(
    _remote: string,
    retention: Retention,
    confirmed: readonly string[],
  ): Observable<void> {
    return this.respond('pruneRemote', () => {
      const selected = this.remoteBackups.slice(retention.keepLast).map(({ name }) => name);
      if (selected.join() !== confirmed.join()) {
        throw new AppError('invalid_input', { field: 'backups', reason: 'changed' });
      }
      this.remoteBackups = this.remoteBackups.slice(0, retention.keepLast);
    });
  }

  private transfer<T>(method: keyof Backend, id: string, produce: () => T): Observable<T> {
    if (!this.pauseTransfers) {
      return this.respond(method, produce);
    }
    return this.transferGate.pipe(
      filter((canceled) => canceled === id),
      take(1),
      switchMap(() => throwError(() => new AppError('cancelled'))),
    );
  }

  getSettings(): Observable<Settings> {
    return this.respond('getSettings', () => this.settings);
  }

  saveSettings(settings: Settings): Observable<Settings> {
    return this.respond('saveSettings', () => (this.settings = settings));
  }

  private respond<T>(method: keyof Backend, produce: () => T): Observable<T> {
    return defer(() => {
      const code = this.failures.get(method);
      const response = code ? throwError(() => new AppError(code)) : defer(() => of(produce()));
      return this.latencyMs > 0 ? timer(this.latencyMs).pipe(switchMap(() => response)) : response;
    });
  }
}
