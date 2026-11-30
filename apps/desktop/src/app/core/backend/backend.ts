import { InjectionToken } from '@angular/core';
import { Observable } from 'rxjs';
import {
  Connection,
  ConnectionTest,
  EngineCapabilities,
  HistoryItem,
  NewConnection,
  Settings,
} from './backend.models';

export interface Backend {
  listConnections(): Observable<readonly Connection[]>;
  addConnection(connection: NewConnection): Observable<Connection>;
  testConnection(name: string): Observable<ConnectionTest>;
  removeConnection(name: string): Observable<void>;
  listCapabilities(): Observable<readonly EngineCapabilities[]>;
  chooseFile(): Observable<string | null>;
  listHistory(): Observable<readonly HistoryItem[]>;
  getSettings(): Observable<Settings>;
  saveSettings(settings: Settings): Observable<Settings>;
}

export const BACKEND = new InjectionToken<Backend>('Backend');
