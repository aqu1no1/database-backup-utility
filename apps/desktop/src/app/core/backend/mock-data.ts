import {
  Artifact,
  Connection,
  ConnectionTest,
  DATABASE_ENGINES,
  EngineCapabilities,
  HistoryItem,
  Remote,
  RemoteBackup,
  Schedule,
  ServerEngine,
  Settings,
  Verification,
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

export const MOCK_PUBLIC_KEY = 'age1ql3z7hjy54pw3hyww5ayyfg7zqgvc7w3j2elw8zmrj2kg5sfn9aqmcac8p';
export const MOCK_KEY_FILE = '/home/user/.config/dbu/identidade.txt';

export const MOCK_ARTIFACTS: Readonly<Record<string, readonly Artifact[]>> = {
  development: [
    {
      id: 'bkp_01JC7Q3M8Z',
      startedAt: '2026-10-20T14:25:00-03:00',
      status: 'verified',
      file: '/home/user/backups/development/my_database-20261020T172500Z.dump.age',
      sizeBytes: 1_288_490_189,
      compressed: false,
      encrypted: true,
      errorCode: null,
    },
    {
      id: 'bkp_01JC6N2K4D',
      startedAt: '2026-10-19T22:05:00-03:00',
      status: 'failed',
      file: null,
      sizeBytes: null,
      compressed: false,
      encrypted: false,
      errorCode: 'backup_failed',
    },
    {
      id: 'bkp_01JC5H9W1T',
      startedAt: '2026-10-18T14:25:00-03:00',
      status: 'verified',
      file: '/home/user/backups/development/my_database-20261018T172500Z.dump',
      sizeBytes: 1_234_567_890,
      compressed: false,
      encrypted: false,
      errorCode: null,
    },
  ],
  loja: [
    {
      id: 'bkp_01JC7P1F6R',
      startedAt: '2026-10-20T13:40:00-03:00',
      status: 'verified',
      file: '/home/user/backups/loja/loja-20261020T164000Z.sql.zst',
      sizeBytes: 48_234_496,
      compressed: true,
      encrypted: false,
      errorCode: null,
    },
  ],
};

export const MOCK_SCHEDULES: readonly Schedule[] = [
  {
    name: 'noite',
    connection: 'development',
    time: '02:30',
    days: ['mon', 'tue', 'wed', 'thu', 'fri', 'sat', 'sun'],
    timezone: 'America/Sao_Paulo',
    remote: null,
    enabled: true,
    nextRunAt: '2026-10-21T02:30:00-03:00',
    lastRun: { status: 'succeeded', at: '2026-10-20T02:30:00-03:00', errorCode: null },
  },
  {
    name: 'semanal',
    connection: 'loja',
    time: '03:00',
    days: ['sun'],
    timezone: 'America/Sao_Paulo',
    remote: null,
    enabled: false,
    nextRunAt: '2026-10-25T03:00:00-03:00',
    lastRun: { status: 'failed', at: '2026-10-18T03:00:00-03:00', errorCode: 'unreachable' },
  },
];

export const MOCK_REMOTE_BACKUPS: readonly RemoteBackup[] = [
  {
    name: 'my_database-20261020T023000Z.dump',
    engine: 'postgresql',
    database: 'my_database',
    host: 'localhost',
    createdAt: '2026-10-20T02:30:00Z',
    sizeBytes: 5_242_880,
  },
  {
    name: 'my_database-20261019T023000Z.dump',
    engine: 'postgresql',
    database: 'my_database',
    host: 'localhost',
    createdAt: '2026-10-19T02:30:00Z',
    sizeBytes: 5_111_808,
  },
];

export const MOCK_REMOTES: readonly Remote[] = [
  {
    name: 'nuvem',
    bucket: 'meus-backups',
    region: 'us-east-1',
    prefix: 'database-backup-utility',
    endpoint: null,
  },
];

export function mockVerification(artifact: Artifact): Verification {
  return {
    id: artifact.id,
    file: artifact.file ?? '',
    sha256: 'a'.repeat(64),
    checksumVerified: true,
    objects: 42,
    tables: 12,
    compressed: artifact.compressed,
    encrypted: artifact.encrypted,
    manifestVersion: artifact.compressed || artifact.encrypted ? 3 : 2,
    createdAt: artifact.startedAt,
  };
}
