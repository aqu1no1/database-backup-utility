import { Injectable, InjectionToken, inject } from '@angular/core';
import { Channel, invoke } from '@tauri-apps/api/core';
import { Observable, catchError, defer, from, map, throwError } from 'rxjs';
import { Backend } from '../backend/backend';
import {
  Artifact,
  BackupRequest,
  BackupUpdate,
  Connection,
  ConnectionTest,
  EngineCapabilities,
  HistoryItem,
  NewConnection,
  RestoreRequest,
  RestoreUpdate,
  Schedule,
  Settings,
  Verification,
} from '../backend/backend.models';
import {
  parseArtifacts,
  parseBackupEvent,
  parseBackupResult,
  parseCapabilities,
  parseChosenFile,
  parseConnection,
  parseConnectionTest,
  parseConnections,
  parseHistory,
  parseNothing,
  parseRestoreEvent,
  parseRestoreResult,
  parseFlag,
  parseSchedules,
  parseSettings,
  parseText,
  parseTexts,
  parseVerification,
  toAppError,
} from './tauri-contract';

export type TauriInvoke = (command: string, args?: Record<string, unknown>) => Promise<unknown>;

export const TAURI_INVOKE = new InjectionToken<TauriInvoke>('TauriInvoke', {
  providedIn: 'root',
  factory: () => (command, args) => invoke(command, args),
});

export interface EventChannel {
  onmessage: (message: unknown) => void;
}

export const TAURI_CHANNEL = new InjectionToken<() => EventChannel>('TauriChannel', {
  providedIn: 'root',
  factory: () => () => new Channel<unknown>(),
});

@Injectable()
export class TauriBackend implements Backend {
  private readonly invoke = inject(TAURI_INVOKE);
  private readonly channel = inject(TAURI_CHANNEL);

  listConnections(): Observable<readonly Connection[]> {
    return this.call('connections_list', parseConnections);
  }

  addConnection(connection: NewConnection): Observable<Connection> {
    return this.call('connections_add', parseConnection, { connection });
  }

  testConnection(name: string): Observable<ConnectionTest> {
    return this.call('connections_test', parseConnectionTest, { name });
  }

  removeConnection(name: string): Observable<void> {
    return this.call('connections_remove', parseNothing, { name });
  }

  listCapabilities(): Observable<readonly EngineCapabilities[]> {
    return this.call('engines_capabilities', parseCapabilities);
  }

  chooseFile(): Observable<string | null> {
    return this.call('plugin:dialog|open', parseChosenFile, {
      options: { multiple: false, directory: false },
    });
  }

  chooseSaveFile(): Observable<string | null> {
    return this.call('plugin:dialog|save', parseChosenFile, { options: {} });
  }

  listArtifacts(connection: string): Observable<readonly Artifact[]> {
    return this.call('artifacts_list', parseArtifacts, { connection });
  }

  startBackup(request: BackupRequest): Observable<BackupUpdate> {
    return this.stream('backup_start', request, parseBackupEvent, (value) => ({
      kind: 'done',
      result: parseBackupResult(value),
    }));
  }

  cancelBackup(job: string): Observable<boolean> {
    return this.call('backup_cancel', parseFlag, { job });
  }

  verifyBackup(id: string, identity: string | null): Observable<Verification> {
    return this.call('backup_verify', parseVerification, { id, identity });
  }

  checkRestore(
    connection: string,
    backup: string,
    identity: string | null,
  ): Observable<Verification> {
    return this.call('restore_check', parseVerification, { connection, backup, identity });
  }

  startRestore(request: RestoreRequest): Observable<RestoreUpdate> {
    return this.stream('restore_start', request, parseRestoreEvent, (value) => ({
      kind: 'done',
      result: parseRestoreResult(value),
    }));
  }

  cancelRestore(job: string): Observable<boolean> {
    return this.call('restore_cancel', parseFlag, { job });
  }

  generateKey(path: string): Observable<string> {
    return this.call('keys_generate', parseText, { path });
  }

  publicKeys(path: string): Observable<readonly string[]> {
    return this.call('keys_public', parseTexts, { path });
  }

  listHistory(): Observable<readonly HistoryItem[]> {
    return this.call('history_list', parseHistory);
  }

  listSchedules(): Observable<readonly Schedule[]> {
    return this.call('schedules_list', parseSchedules);
  }

  setScheduleEnabled(name: string, enabled: boolean): Observable<readonly Schedule[]> {
    return this.call('schedules_set_enabled', parseSchedules, { name, enabled });
  }

  getSettings(): Observable<Settings> {
    return this.call('settings_get', parseSettings);
  }

  saveSettings(settings: Settings): Observable<Settings> {
    return this.call('settings_set', parseSettings, { settings });
  }

  private stream<T>(
    command: string,
    request: unknown,
    parseEvent: (value: unknown) => T,
    parseResult: (value: unknown) => T,
  ): Observable<T> {
    return new Observable<T>((subscriber) => {
      const onEvent = this.channel();
      onEvent.onmessage = (message) => {
        try {
          subscriber.next(parseEvent(message));
        } catch (error: unknown) {
          subscriber.error(toAppError(error));
        }
      };
      this.invoke(command, { request, onEvent }).then(
        (value) => {
          try {
            subscriber.next(parseResult(value));
            subscriber.complete();
          } catch (error: unknown) {
            subscriber.error(toAppError(error));
          }
        },
        (error: unknown) => subscriber.error(toAppError(error)),
      );
    });
  }

  private call<T>(
    command: string,
    parse: (value: unknown) => T,
    args?: Record<string, unknown>,
  ): Observable<T> {
    return defer(() => from(this.invoke(command, args))).pipe(
      map(parse),
      catchError((error: unknown) => throwError(() => toAppError(error))),
    );
  }
}
