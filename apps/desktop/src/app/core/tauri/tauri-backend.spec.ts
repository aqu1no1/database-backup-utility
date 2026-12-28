import { TestBed } from '@angular/core/testing';
import { firstValueFrom } from 'rxjs';
import { AppError, ERROR_CODES } from '../backend/backend.models';
import {
  BackupUpdate,
  NewConnection,
  NewSchedule,
  RestoreRequest,
  RestoreUpdate,
} from '../backend/backend.models';
import artifacts from './contract/artifacts.json';
import backupEvents from './contract/backup-events.json';
import backupResult from './contract/backup-result.json';
import capabilities from './contract/capabilities.json';
import connectionTest from './contract/connection-test.json';
import connections from './contract/connections.json';
import errorCodes from './contract/error-codes.json';
import history from './contract/history.json';
import newConnection from './contract/new-connection.json';
import newRemote from './contract/new-remote.json';
import newSchedule from './contract/new-schedule.json';
import remoteBackups from './contract/remote-backups.json';
import remotes from './contract/remotes.json';
import restoreEvents from './contract/restore-events.json';
import restoreRequests from './contract/restore-requests.json';
import restoreResult from './contract/restore-result.json';
import schedules from './contract/schedules.json';
import settings from './contract/settings.json';
import timerStates from './contract/timer-states.json';
import verification from './contract/verification.json';
import {
  EventChannel,
  TAURI_CHANNEL,
  TAURI_INVOKE,
  TauriBackend,
  TauriInvoke,
} from './tauri-backend';

interface Call {
  readonly command: string;
  readonly args?: Record<string, unknown>;
}

describe('TauriBackend', () => {
  let calls: Call[];

  function backend(
    respond: (command: string, args?: Record<string, unknown>) => Promise<unknown>,
  ): TauriBackend {
    calls = [];
    const invoke: TauriInvoke = (command, args) => {
      calls.push({ command, args });
      return respond(command, args);
    };
    const channel = (): EventChannel => ({ onmessage: () => undefined });
    TestBed.configureTestingModule({
      providers: [
        TauriBackend,
        { provide: TAURI_INVOKE, useValue: invoke },
        { provide: TAURI_CHANNEL, useValue: channel },
      ],
    });
    return TestBed.inject(TauriBackend);
  }

  it('accepts exactly what the Rust commands return', async () => {
    const responses: Record<string, unknown> = {
      history_list: history,
      connections_list: connections,
      schedules_list: schedules,
      schedules_set_enabled: schedules,
      settings_get: settings,
      settings_set: settings,
    };
    const tauri = backend(async (command) => responses[command]);

    expect(await firstValueFrom(tauri.listHistory())).toEqual(history);
    expect(await firstValueFrom(tauri.listConnections())).toEqual(connections);
    expect(await firstValueFrom(tauri.listSchedules())).toEqual(schedules);
    expect(await firstValueFrom(tauri.setScheduleEnabled('noite', false))).toEqual(schedules);
    expect(await firstValueFrom(tauri.getSettings())).toEqual(settings);
    expect(
      await firstValueFrom(
        tauri.saveSettings({ runner: 'docker', backupDirectory: '/srv/backups' }),
      ),
    ).toEqual(settings);
    expect(calls.map(({ command }) => command)).toEqual([
      'history_list',
      'connections_list',
      'schedules_list',
      'schedules_set_enabled',
      'settings_get',
      'settings_set',
    ]);
    expect(calls.at(-1)?.args).toEqual({
      settings: { runner: 'docker', backupDirectory: '/srv/backups' },
    });
  });

  it('reads every timer state and rejects an unknown one', async () => {
    for (const state of timerStates) {
      const tauri = backend(async () => state);
      expect(await firstValueFrom(tauri.setTimer(true))).toBe(state);
      expect(calls).toEqual([{ command: 'schedules_set_timer', args: { enabled: true } }]);
      TestBed.resetTestingModule();
    }

    const tauri = backend(async () => 'other');
    await expect(firstValueFrom(tauri.getTimer())).rejects.toMatchObject({ code: 'internal' });
  });

  it('sends a new connection in the shape the Rust command reads', async () => {
    const responses: Record<string, unknown> = {
      connections_add: connections[1],
      connections_test: connectionTest,
      connections_remove: null,
      engines_capabilities: capabilities,
      'plugin:dialog|open': '/home/user/app.sqlite3',
    };
    const tauri = backend(async (command) => responses[command]);

    expect(await firstValueFrom(tauri.addConnection(newConnection as NewConnection))).toEqual(
      connections[1],
    );
    expect(await firstValueFrom(tauri.testConnection('development'))).toEqual(connectionTest);
    await firstValueFrom(tauri.removeConnection('development'));
    expect(await firstValueFrom(tauri.listCapabilities())).toEqual(capabilities);
    expect(await firstValueFrom(tauri.chooseFile())).toBe('/home/user/app.sqlite3');
    expect(calls.map(({ command, args }) => [command, args])).toEqual([
      ['connections_add', { connection: newConnection }],
      ['connections_test', { name: 'development' }],
      ['connections_remove', { name: 'development' }],
      ['engines_capabilities', undefined],
      ['plugin:dialog|open', { options: { multiple: false, directory: false } }],
    ]);
  });

  it('creates schedules and S3 remotes in the shape the Rust commands read', async () => {
    const responses: Record<string, unknown> = {
      schedules_add: schedules,
      schedules_remove: schedules,
      remotes_list: remotes,
      remotes_add: remotes,
      remotes_test: null,
      remotes_remove: remotes,
      remotes_upload: null,
    };
    const tauri = backend(async (command) => responses[command]);

    expect(await firstValueFrom(tauri.addSchedule(newSchedule as NewSchedule))).toEqual(schedules);
    expect(await firstValueFrom(tauri.removeSchedule('noite'))).toEqual(schedules);
    expect(await firstValueFrom(tauri.listRemotes())).toEqual(remotes);
    expect(await firstValueFrom(tauri.addRemote(newRemote))).toEqual(remotes);
    await firstValueFrom(tauri.testRemote('nuvem'));
    expect(await firstValueFrom(tauri.removeRemote('nuvem'))).toEqual(remotes);
    await firstValueFrom(tauri.uploadBackup('nuvem', 'bkp-1', 't-1'));
    expect(calls.map(({ command, args }) => [command, args])).toEqual([
      ['schedules_add', { schedule: newSchedule }],
      ['schedules_remove', { name: 'noite' }],
      ['remotes_list', undefined],
      ['remotes_add', { remote: newRemote }],
      ['remotes_test', { name: 'nuvem' }],
      ['remotes_remove', { name: 'nuvem' }],
      ['remotes_upload', { name: 'nuvem', backup: 'bkp-1', transfer: 't-1' }],
    ]);
  });

  it('lists, downloads, cancels and prunes the backups of a storage', async () => {
    const responses: Record<string, unknown> = {
      remotes_backups: remoteBackups,
      remotes_download: 'bkp-9',
      remotes_cancel: true,
      remotes_prune_plan: remoteBackups.backups,
      remotes_prune: null,
    };
    const tauri = backend(async (command) => responses[command]);
    const retention = { keepLast: 7, olderThanDays: null };

    expect(await firstValueFrom(tauri.listRemoteBackups('nuvem'))).toEqual(remoteBackups);
    expect(await firstValueFrom(tauri.downloadBackup('nuvem', 'app.dump', 'prod', 't-1'))).toBe(
      'bkp-9',
    );
    expect(await firstValueFrom(tauri.cancelTransfer('t-1'))).toBe(true);
    expect(await firstValueFrom(tauri.planPrune('nuvem', retention))).toEqual(
      remoteBackups.backups,
    );
    await firstValueFrom(tauri.pruneRemote('nuvem', retention, ['app.dump']));
    expect(calls.map(({ command, args }) => [command, args])).toEqual([
      ['remotes_backups', { name: 'nuvem' }],
      [
        'remotes_download',
        { name: 'nuvem', backup: 'app.dump', connection: 'prod', transfer: 't-1' },
      ],
      ['remotes_cancel', { transfer: 't-1' }],
      ['remotes_prune_plan', { name: 'nuvem', retention }],
      ['remotes_prune', { name: 'nuvem', retention, confirmed: ['app.dump'] }],
    ]);
  });

  it('streams backup progress from the channel and ends with the result', async () => {
    const tauri = backend(async (command, args) => {
      const channel = args?.['onEvent'] as EventChannel;
      for (const event of backupEvents) {
        channel.onmessage(event);
      }
      return backupResult;
    });
    const updates: BackupUpdate[] = [];
    const request = { connection: 'prod', compress: false, recipients: [], recipientsFile: null };

    await new Promise<void>((resolve, reject) =>
      tauri.startBackup(request).subscribe({
        next: (update) => updates.push(update),
        error: reject,
        complete: resolve,
      }),
    );

    expect(updates).toEqual([...backupEvents, { kind: 'done', result: backupResult }]);
    expect(calls[0]?.command).toBe('backup_start');
    expect(calls[0]?.args?.['request']).toEqual(request);
  });

  it('turns a failed backup into an AppError', async () => {
    const tauri = backend(() => Promise.reject({ code: 'backup_failed', params: {} }));

    await expect(
      firstValueFrom(
        tauri.startBackup({
          connection: 'prod',
          compress: false,
          recipients: [],
          recipientsFile: null,
        }),
      ),
    ).rejects.toEqual(new AppError('backup_failed'));
  });

  it('reads artifacts, verification and keys in the Rust shape', async () => {
    const responses: Record<string, unknown> = {
      artifacts_list: artifacts,
      backup_verify: verification,
      backup_cancel: true,
      keys_generate: 'age1chave',
      keys_public: ['age1chave'],
      'plugin:dialog|save': '/home/user/backup.key',
    };
    const tauri = backend(async (command) => responses[command]);

    expect(await firstValueFrom(tauri.listArtifacts('prod'))).toEqual(artifacts);
    expect(await firstValueFrom(tauri.verifyBackup('bkp-1', '/home/user/backup.key'))).toEqual(
      verification,
    );
    expect(await firstValueFrom(tauri.cancelBackup('job-1'))).toBe(true);
    expect(await firstValueFrom(tauri.generateKey('/home/user/backup.key'))).toBe('age1chave');
    expect(await firstValueFrom(tauri.publicKeys('/home/user/backup.key'))).toEqual(['age1chave']);
    expect(await firstValueFrom(tauri.chooseSaveFile())).toBe('/home/user/backup.key');
    expect(calls.map(({ command, args }) => [command, args])).toEqual([
      ['artifacts_list', { connection: 'prod' }],
      ['backup_verify', { id: 'bkp-1', identity: '/home/user/backup.key' }],
      ['backup_cancel', { job: 'job-1' }],
      ['keys_generate', { path: '/home/user/backup.key' }],
      ['keys_public', { path: '/home/user/backup.key' }],
      ['plugin:dialog|save', { options: {} }],
    ]);
  });

  it('sends both restore destinations and streams the stages and the result', async () => {
    const tauri = backend(async (command, args) => {
      if (command !== 'restore_start') {
        return command === 'restore_check' ? verification : true;
      }
      const channel = args?.['onEvent'] as EventChannel;
      for (const event of restoreEvents) {
        channel.onmessage(event);
      }
      return restoreResult;
    });

    expect(await firstValueFrom(tauri.checkRestore('prod', 'bkp-1', null))).toEqual(verification);
    expect(calls[0]).toEqual({
      command: 'restore_check',
      args: { connection: 'prod', backup: 'bkp-1', identity: null },
    });
    for (const request of restoreRequests as RestoreRequest[]) {
      const updates: RestoreUpdate[] = [];
      await new Promise<void>((resolve, reject) =>
        tauri.startRestore(request).subscribe({
          next: (update) => updates.push(update),
          error: reject,
          complete: resolve,
        }),
      );
      expect(updates).toEqual([...restoreEvents, { kind: 'done', result: restoreResult }]);
      expect(calls.at(-1)?.args?.['request']).toEqual(request);
    }
    expect(await firstValueFrom(tauri.cancelRestore('job-1'))).toBe(true);
    expect(calls.at(-1)).toEqual({ command: 'restore_cancel', args: { job: 'job-1' } });
  });

  it('returns no file when the dialog is closed', async () => {
    const tauri = backend(async () => null);

    expect(await firstValueFrom(tauri.chooseFile())).toBeNull();
  });

  it('knows every error code the Rust side can send', () => {
    expect([...ERROR_CODES]).toEqual(errorCodes);
  });

  it('turns a command error into an AppError with its params', async () => {
    const tauri = backend(() =>
      Promise.reject({ code: 'invalid_input', params: { field: 'backupDirectory' } }),
    );

    await expect(firstValueFrom(tauri.getSettings())).rejects.toEqual(
      new AppError('invalid_input', { field: 'backupDirectory' }),
    );
  });

  it.each<[string, () => Promise<unknown>]>([
    ['an unknown failure', () => Promise.reject(new Error('ipc closed'))],
    ['an unknown error code', () => Promise.reject({ code: 'disk_full', params: {} })],
    ['an unexpected status', async () => [{ ...history[0], status: 'paused' }]],
    ['a missing field', async () => [{ ...history[0], startedAt: undefined }]],
    ['an object instead of a list', async () => ({ items: history })],
  ])('reports %s as an internal error', async (_, respond) => {
    const tauri = backend(respond);

    await expect(firstValueFrom(tauri.listHistory())).rejects.toEqual(new AppError('internal'));
  });

  it('refuses connections with an invalid port, TLS or file', async () => {
    for (const connection of [
      { ...connections[1], port: 70000 },
      { ...connections[1], tls: 'maybe' },
      { ...connections[1], validated: 'yes' },
      { ...connections[0], path: undefined },
    ]) {
      const tauri = backend(async () => [connection]);

      await expect(firstValueFrom(tauri.listConnections())).rejects.toEqual(
        new AppError('internal'),
      );
      TestBed.resetTestingModule();
    }
  });
});
