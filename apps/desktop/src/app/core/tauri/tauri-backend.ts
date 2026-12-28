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
  parseRemoteBackupList,
  parseRemoteBackups,
  parseRemotes,
  parseSchedules,
  parseSettings,
  parseText,
  parseTexts,
  parseTimerState,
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

  addSchedule(schedule: NewSchedule): Observable<readonly Schedule[]> {
    return this.call('schedules_add', parseSchedules, { schedule });
  }

  removeSchedule(name: string): Observable<readonly Schedule[]> {
    return this.call('schedules_remove', parseSchedules, { name });
  }

  getTimer(): Observable<TimerState> {
    return this.call('schedules_timer', parseTimerState);
  }

  setTimer(enabled: boolean): Observable<TimerState> {
    return this.call('schedules_set_timer', parseTimerState, { enabled });
  }

  listRemotes(): Observable<readonly Remote[]> {
    return this.call('remotes_list', parseRemotes);
  }

  addRemote(remote: NewRemote): Observable<readonly Remote[]> {
    return this.call('remotes_add', parseRemotes, { remote });
  }

  testRemote(name: string): Observable<void> {
    return this.call('remotes_test', parseNothing, { name });
  }

  removeRemote(name: string): Observable<readonly Remote[]> {
    return this.call('remotes_remove', parseRemotes, { name });
  }

  uploadBackup(remote: string, backup: string, transfer: string): Observable<void> {
    return this.call('remotes_upload', parseNothing, { name: remote, backup, transfer });
  }

  listRemoteBackups(remote: string): Observable<RemoteBackups> {
    return this.call('remotes_backups', parseRemoteBackups, { name: remote });
  }

  downloadBackup(
    remote: string,
    backup: string,
    connection: string,
    transfer: string,
  ): Observable<string> {
    return this.call('remotes_download', parseText, { name: remote, backup, connection, transfer });
  }

  cancelTransfer(transfer: string): Observable<boolean> {
    return this.call('remotes_cancel', parseFlag, { transfer });
  }

  planPrune(remote: string, retention: Retention): Observable<readonly RemoteBackup[]> {
    return this.call('remotes_prune_plan', parseRemoteBackupList, { name: remote, retention });
  }

  pruneRemote(
    remote: string,
    retention: Retention,
    confirmed: readonly string[],
  ): Observable<void> {
    return this.call('remotes_prune', parseNothing, { name: remote, retention, confirmed });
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
