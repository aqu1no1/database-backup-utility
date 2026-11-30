import {
  Connection,
  ConnectionTest,
  DATABASE_ENGINES,
  EngineCapabilities,
  HistoryItem,
  ServerEngine,
  Settings,
} from './backend.models';

export const MOCK_CONNECTIONS: readonly Connection[] = [
  {
    name: 'development',
    engine: 'postgresql',
    host: 'localhost',
    port: 5432,
    database: 'my_database',
    user: 'postgres',
    tls: 'auto',
    authDatabase: null,
    validated: true,
  },
  {
    name: 'loja',
    engine: 'mysql',
    host: 'localhost',
    port: 3306,
    database: 'loja',
    user: 'backup',
    tls: 'auto',
    authDatabase: null,
    validated: true,
  },
  {
    name: 'blog',
    engine: 'mariadb',
    host: 'db.interno',
    port: 3307,
    database: 'blog',
    user: 'backup',
    tls: 'verify-full',
    authDatabase: null,
    validated: false,
  },
  {
    name: 'eventos',
    engine: 'mongodb',
    host: 'localhost',
    port: 27017,
    database: 'eventos',
    user: 'backup',
    tls: 'auto',
    authDatabase: 'admin',
    validated: true,
  },
  { name: 'app-local', engine: 'sqlite', path: './data/app.db' },
];

export const MOCK_TOOLS: Record<ServerEngine, string> = {
  postgresql: 'pg_dump / pg_restore',
  mysql: 'mysqldump / mysql',
  mariadb: 'mariadb-dump / mariadb',
  mongodb: 'mongodump / mongorestore',
};

export function mockConnectionTest(engine: ServerEngine): ConnectionTest {
  return { serverVersion: '16.4', tools: MOCK_TOOLS[engine], toolVersion: '16.4', runner: 'native' };
}

export const MOCK_SQLITE_FILE = './data/escolhido.sqlite3';

export const MOCK_HISTORY: readonly HistoryItem[] = [
  {
    id: 'bkp_01JC7T5N9P',
    kind: 'backup',
    engine: 'postgresql',
    source: 'development',
    destination: 'local',
    startedAt: '2026-10-21T14:20:00-03:00',
    status: 'running',
    errorCode: null,
  },
  {
    id: 'rst_01JC7R0A2B',
    kind: 'restore',
    engine: 'postgresql',
    source: 'bkp_01JC7Q3M8Z',
    destination: 'my_database_restore',
    startedAt: '2026-10-20T15:10:00-03:00',
    status: 'completed',
    errorCode: null,
  },
  {
    id: 'bkp_01JC7Q3M8Z',
    kind: 'backup',
    engine: 'postgresql',
    source: 'development',
    destination: 'local',
    startedAt: '2026-10-20T14:25:00-03:00',
    status: 'verified',
    errorCode: null,
  },
  {
    id: 'bkp_01JC7P1F6R',
    kind: 'backup',
    engine: 'mysql',
    source: 'loja',
    destination: 'local',
    startedAt: '2026-10-20T13:40:00-03:00',
    status: 'verified',
    errorCode: null,
  },
  {
    id: 'bkp_01JC6N2K4D',
    kind: 'backup',
    engine: 'postgresql',
    source: 'development',
    destination: 'local',
    startedAt: '2026-10-19T22:05:00-03:00',
    status: 'failed',
    errorCode: 'backup_failed',
  },
  {
    id: 'bkp_01JC6A8V3Q',
    kind: 'backup',
    engine: 'mongodb',
    source: 'eventos',
    destination: 'local',
    startedAt: '2026-10-19T18:30:00-03:00',
    status: 'verified',
    errorCode: null,
  },
  {
    id: 'bkp_01JC5D2M7X',
    kind: 'backup',
    engine: 'sqlite',
    source: 'app-local',
    destination: 'local',
    startedAt: '2026-10-18T09:15:00-03:00',
    status: 'verified',
    errorCode: null,
  },
];

export const MOCK_SETTINGS: Settings = { runner: 'native', backupDirectory: './backups/' };

export const MOCK_CAPABILITIES: readonly EngineCapabilities[] = DATABASE_ENGINES.map<EngineCapabilities>(
  (engine) => ({
    engine,
    capabilities: [
      { operation: 'connection_test', support: engine === 'sqlite' ? 'unsupported' : 'supported' },
      { operation: 'full_backup', support: 'supported' },
      { operation: 'verify', support: 'supported' },
      { operation: 'restore', support: 'supported' },
      {
        operation: 'restore_overwrite',
        support: engine === 'postgresql' || engine === 'sqlite' ? 'supported' : 'unsupported',
      },
      { operation: 'selective_restore', support: 'unsupported' },
      { operation: 'incremental_backup', support: 'unsupported' },
      { operation: 'differential_backup', support: 'unsupported' },
      { operation: 'point_in_time_recovery', support: 'unsupported' },
      { operation: 'compression', support: 'supported' },
      { operation: 'encryption', support: 'supported' },
      { operation: 'docker_runner', support: engine === 'sqlite' ? 'unsupported' : 'supported' },
    ],
  }),
);
