import { Injectable } from '@angular/core';
import {
  Observable,
  Subject,
  concat,
  concatMap,
  defer,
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
  Settings,
  Verification,
} from './backend.models';
import {
  MOCK_ARTIFACTS,
  MOCK_CAPABILITIES,
  MOCK_CONNECTIONS,
  MOCK_HISTORY,
  MOCK_KEY_FILE,
  MOCK_PUBLIC_KEY,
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
  artifacts: Record<string, readonly Artifact[]> = { ...MOCK_ARTIFACTS };
  pauseBackups = false;
  readonly backups: BackupRequest[] = [];

  private readonly backupGate = new Subject<'resume' | 'cancel'>();
  private backupRunning = false;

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
      this.backupRunning = true;
      const code = this.failures.get('startBackup');
      const connection = this.connections.find(({ name }) => name === request.connection);
      const encrypted = request.recipients.length > 0 || request.recipientsFile !== null;
      const compressed = request.compress && connection?.engine !== 'postgresql';
      const head: BackupUpdate[] = [
        { kind: 'stage', stage: 'connection_validated' },
        { kind: 'stage', stage: 'dump' },
        { kind: 'bytes', written: 1_048_576 },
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
      const gate = this.pauseBackups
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
        finalize(() => (this.backupRunning = false)),
      );
    });
  }

  resumeBackup(): void {
    this.backupGate.next('resume');
  }

  cancelBackup(): Observable<boolean> {
    return this.respond('cancelBackup', () => {
      const running = this.backupRunning;
      this.backupGate.next('cancel');
      return running;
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
