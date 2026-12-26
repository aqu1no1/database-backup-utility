import { Connection } from '../../core/backend/backend.models';

export function connectionAddress(connection: Connection): string {
  return connection.engine === 'sqlite'
    ? connection.path
    : `${connection.host}:${connection.port}/${connection.database}`;
}

export function connectionDirectory(backupDirectory: string, connection: string): string {
  return `${backupDirectory.replace(/\/+$/, '')}/${connection}/`;
}
