import { Connection } from '../../core/backend/backend.models';

export function originName(connection: Connection): string {
  return connection.engine === 'sqlite'
    ? (connection.path.split(/[\\/]/).at(-1) ?? connection.path)
    : connection.database;
}

export function suggestedTarget(connection: Connection): string {
  if (connection.engine !== 'sqlite') {
    return `${connection.database}_restore`;
  }
  const name = originName(connection);
  const directory = connection.path.slice(0, connection.path.length - name.length);
  const dot = name.lastIndexOf('.');
  return dot > 0
    ? `${directory}${name.slice(0, dot)}.restore${name.slice(dot)}`
    : `${directory}${name}.restore`;
}

export function targetAddress(connection: Connection, target: string): string {
  return connection.engine === 'sqlite'
    ? target
    : `${connection.host}:${connection.port}/${target}`;
}
