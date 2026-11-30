import { Injectable } from '@angular/core';
import { Observable, defer, of, switchMap, throwError, timer } from 'rxjs';
import { Backend } from './backend';
import {
  AppError,
  Connection,
  ConnectionTest,
  EngineCapabilities,
  ErrorCode,
  HistoryItem,
  NewConnection,
  Settings,
} from './backend.models';
import {
  MOCK_CAPABILITIES,
  MOCK_CONNECTIONS,
  MOCK_HISTORY,
  MOCK_SETTINGS,
  MOCK_SQLITE_FILE,
  mockConnectionTest,
} from './mock-data';

const LATENCY_MS = 250;

@Injectable()
export class MockBackend implements Backend {
  latencyMs = LATENCY_MS;
  connections: readonly Connection[] = MOCK_CONNECTIONS;
  history: readonly HistoryItem[] = MOCK_HISTORY;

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
