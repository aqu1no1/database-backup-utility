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
  RestoreRequest,
  RestoreUpdate,
  Schedule,
  Settings,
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
  getSettings(): Observable<Settings>;
  saveSettings(settings: Settings): Observable<Settings>;
}

export const BACKEND = new InjectionToken<Backend>('Backend');
