import { Component, DestroyRef, computed, inject, signal } from '@angular/core';
import { takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { FormControl, FormGroup, ReactiveFormsModule, Validators } from '@angular/forms';
import { Router, RouterLink } from '@angular/router';
import { TranslocoDirective } from '@jsverse/transloco';
import { BACKEND } from '../../core/backend/backend';
import {
  AppError,
  DATABASE_ENGINES,
  DEFAULT_AUTH_DATABASE,
  DEFAULT_PORTS,
  DatabaseEngine,
  ENGINE_LABELS,
  NewConnection,
  TLS_MODES,
  TlsMode,
} from '../../core/backend/backend.models';
import { ErrorAlert } from '../../shared/ui/alert/error-alert';
import { Button } from '../../shared/ui/button/button';
import { Note } from '../../shared/ui/card/note';
import { Control } from '../../shared/ui/field/control';
import { Field } from '../../shared/ui/field/field';
import { FilePicker } from '../../shared/ui/file-picker/file-picker';
import { PageHeader } from '../../shared/ui/page-header/page-header';
import { Segmented, SegmentedOption } from '../../shared/ui/segmented/segmented';
import { ConnectionFailure, ConnectionTarget } from './connection-failure';

type Translate = (key: string, params?: Record<string, unknown>) => string;
type FieldName = 'name' | 'database' | 'host' | 'port' | 'user' | 'authDatabase' | 'password';
type Mode = 'idle' | 'saving' | 'testing';

interface ServerFieldError {
  readonly field: string;
  readonly reason: string | null;
}

const NAME_PATTERN = /^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$/;
const SERVER_FIELDS: readonly FieldName[] = ['name', 'database', 'host', 'port', 'user', 'password'];

/**
 * Nova conexão (C2): os campos mudam com o tipo de banco. Servidores pedem host, porta, usuário,
 * senha e TLS, e podem ser testados antes de salvar; SQLite pede só o arquivo. A senha vai para o
 * keychain pelo backend e nunca volta à tela. Se o teste falhar, mostra o erro (C4) sem perder o
 * que foi digitado.
 */
@Component({
  selector: 'app-connection-form-page',
  imports: [
    Button,
    ConnectionFailure,
    Control,
    ErrorAlert,
    Field,
    FilePicker,
    Note,
    PageHeader,
    ReactiveFormsModule,
    RouterLink,
    Segmented,
    TranslocoDirective,
  ],
  host: { class: 'flex flex-col gap-7' },
  templateUrl: './connection-form-page.html',
})
export class ConnectionFormPage {
  private readonly backend = inject(BACKEND);
  private readonly router = inject(Router);
  private readonly destroyRef = inject(DestroyRef);

  protected readonly form = new FormGroup({
    name: new FormControl('', {
      nonNullable: true,
      validators: [Validators.required, Validators.pattern(NAME_PATTERN)],
    }),
    database: new FormControl('', { nonNullable: true, validators: [Validators.required] }),
    host: new FormControl('localhost', { nonNullable: true, validators: [Validators.required] }),
    port: new FormControl(DEFAULT_PORTS.postgresql, {
      nonNullable: true,
      validators: [Validators.required, Validators.min(1), Validators.max(65535)],
    }),
    user: new FormControl('', { nonNullable: true, validators: [Validators.required] }),
    authDatabase: new FormControl(DEFAULT_AUTH_DATABASE, { nonNullable: true }),
    password: new FormControl('', { nonNullable: true, validators: [Validators.required] }),
  });

  protected readonly engine = signal<DatabaseEngine>('postgresql');
  protected readonly tls = signal<TlsMode>('auto');
  protected readonly path = signal<string | null>(null);
  protected readonly submitted = signal(false);
  protected readonly mode = signal<Mode>('idle');
  protected readonly failure = signal<unknown>(null);
  protected readonly failedTarget = signal<ConnectionTarget | null>(null);
  protected readonly saveError = signal<unknown>(null);
  protected readonly serverField = signal<ServerFieldError | null>(null);

  protected readonly busy = computed(() => this.mode() !== 'idle');
  protected readonly isSqlite = computed(() => this.engine() === 'sqlite');
  protected readonly isMysqlFamily = computed(
    () => this.engine() === 'mysql' || this.engine() === 'mariadb',
  );

  protected readonly engineOptions: readonly SegmentedOption<DatabaseEngine>[] =
    DATABASE_ENGINES.map((engine) => ({ value: engine, label: ENGINE_LABELS[engine] }));

  protected tlsOptions(t: Translate): readonly SegmentedOption<TlsMode>[] {
    return TLS_MODES.map((mode) => ({
      value: mode,
      label: t('connections.tls.' + mode),
      hint: t('connections.tlsHint.' + mode),
    }));
  }

  protected selectEngine(engine: DatabaseEngine): void {
    const previous = this.engine();
    this.engine.set(engine);
    this.serverField.set(null);
    this.saveError.set(null);
    const port = this.form.controls.port;
    if (engine !== 'sqlite' && previous !== 'sqlite' && port.value === DEFAULT_PORTS[previous]) {
      port.setValue(DEFAULT_PORTS[engine]);
    } else if (engine !== 'sqlite' && previous === 'sqlite') {
      port.setValue(DEFAULT_PORTS[engine]);
    }
  }

  protected chooseFile(): void {
    this.backend
      .chooseFile()
      .pipe(takeUntilDestroyed(this.destroyRef))
      .subscribe((file) => {
        if (file) {
          this.path.set(file);
        }
      });
  }

  protected fieldError(field: FieldName, t: Translate): string | null {
    const server = this.serverField();
    if (server?.field === field) {
      return server.reason === 'exists'
        ? t('connections.form.errors.nameTaken')
        : t('connections.form.errors.invalid');
    }
    if (!this.submitted()) {
      return null;
    }
    const control = this.form.controls[field];
    if (control.hasError('required')) {
      return t('connections.form.errors.required');
    }
    if (control.hasError('pattern')) {
      return t('connections.form.errors.name');
    }
    if (control.hasError('min') || control.hasError('max')) {
      return t('connections.form.errors.port');
    }
    return null;
  }

  protected fileError(t: Translate): string | null {
    const server = this.serverField();
    if (server?.field === 'path') {
      return t('connections.form.errors.invalid');
    }
    return this.submitted() && !this.path() ? t('connections.form.errors.file') : null;
  }

  protected submit(test: boolean): void {
    this.submitted.set(true);
    this.serverField.set(null);
    this.saveError.set(null);
    this.failure.set(null);
    const connection = this.build(test);
    if (!connection) {
      return;
    }
    this.failedTarget.set(
      connection.engine === 'sqlite'
        ? null
        : {
            engine: connection.engine,
            host: connection.host,
            port: connection.port,
            database: connection.database,
            user: connection.user,
            tls: connection.tls,
          },
    );
    this.mode.set(test ? 'testing' : 'saving');
    this.backend
      .addConnection(connection)
      .pipe(takeUntilDestroyed(this.destroyRef))
      .subscribe({
        next: (saved) => {
          this.mode.set('idle');
          this.form.controls.password.reset();
          const target =
            test && saved.engine !== 'sqlite'
              ? ['/connections', saved.name, 'test']
              : ['/connections'];
          void this.router.navigate(target);
        },
        error: (error: unknown) => {
          this.mode.set('idle');
          const field = error instanceof AppError ? error.params['field'] : undefined;
          if (error instanceof AppError && error.code === 'invalid_input' && field) {
            this.serverField.set({ field, reason: error.params['reason'] ?? null });
          } else if (test) {
            this.failure.set(error);
          } else {
            this.saveError.set(error);
          }
        },
      });
  }

  private build(test: boolean): NewConnection | null {
    const engine = this.engine();
    const controls = this.form.controls;
    if (engine === 'sqlite') {
      const path = this.path();
      if (controls.name.invalid || !path) {
        return null;
      }
      return { name: controls.name.value, engine, path, test: false };
    }
    if (SERVER_FIELDS.some((field) => controls[field].invalid)) {
      return null;
    }
    const authDatabase = controls.authDatabase.value.trim();
    return {
      name: controls.name.value,
      engine,
      host: controls.host.value.trim(),
      port: Number(controls.port.value),
      database: controls.database.value,
      user: controls.user.value,
      tls: this.tls(),
      authDatabase: engine === 'mongodb' ? authDatabase || DEFAULT_AUTH_DATABASE : null,
      password: controls.password.value,
      test,
    };
  }
}
