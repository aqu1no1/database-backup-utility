import { InjectionToken } from '@angular/core';
import { Observable } from 'rxjs';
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
} from './backend.models';

export interface Backend {
  listConnections(): Observable<readonly Connection[]>;
  addConnection(connection: NewConnection): Observable<Connection>;
  testConnection(name: string): Observable<ConnectionTest>;
  removeConnection(name: string): Observable<void>;
  listCapabilities(): Observable<readonly EngineCapabilities[]>;
  chooseFile(): Observable<string | null>;
  chooseSaveFile(): Observable<string | null>;
  listArtifacts(connection: string): Observable<readonly Artifact[]>;
  startBackup(request: BackupRequest): Observable<BackupUpdate>;
  cancelBackup(job: string): Observable<boolean>;
  verifyBackup(id: string, identity: string | null): Observable<Verification>;
  checkRestore(
    connection: string,
    backup: string,
    identity: string | null,
  ): Observable<Verification>;
  startRestore(request: RestoreRequest): Observable<RestoreUpdate>;
  cancelRestore(job: string): Observable<boolean>;
  generateKey(path: string): Observable<string>;
  publicKeys(path: string): Observable<readonly string[]>;
  listHistory(): Observable<readonly HistoryItem[]>;
  listSchedules(): Observable<readonly Schedule[]>;
  setScheduleEnabled(name: string, enabled: boolean): Observable<readonly Schedule[]>;
  addSchedule(schedule: NewSchedule): Observable<readonly Schedule[]>;
  removeSchedule(name: string): Observable<readonly Schedule[]>;
  getTimer(): Observable<TimerState>;
  setTimer(enabled: boolean): Observable<TimerState>;
  listRemotes(): Observable<readonly Remote[]>;
  addRemote(remote: NewRemote): Observable<readonly Remote[]>;
  testRemote(name: string): Observable<void>;
  removeRemote(name: string): Observable<readonly Remote[]>;
  uploadBackup(remote: string, backup: string, transfer: string): Observable<void>;
  listRemoteBackups(remote: string): Observable<RemoteBackups>;
  downloadBackup(
    remote: string,
    backup: string,
    connection: string,
    transfer: string,
  ): Observable<string>;
  cancelTransfer(transfer: string): Observable<boolean>;
  planPrune(remote: string, retention: Retention): Observable<readonly RemoteBackup[]>;
  pruneRemote(
    remote: string,
    retention: Retention,
    confirmed: readonly string[],
  ): Observable<void>;
  getSettings(): Observable<Settings>;
  saveSettings(settings: Settings): Observable<Settings>;
}

export const BACKEND = new InjectionToken<Backend>('Backend');
