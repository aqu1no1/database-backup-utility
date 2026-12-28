import { Component, DestroyRef, computed, inject, input, signal } from '@angular/core';
import { rxResource, takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { RouterLink } from '@angular/router';
import { TranslocoDirective } from '@jsverse/transloco';
import { BACKEND } from '../../core/backend/backend';
import {
  AppError,
  BackupResult,
  BackupStage,
  DatabaseEngine,
  ENGINE_LABELS,
} from '../../core/backend/backend.models';
import { FileSizePipe } from '../../shared/pipes/format.pipes';
import { Alert } from '../../shared/ui/alert/alert';
import { ErrorAlert } from '../../shared/ui/alert/error-alert';
import { StatusBadge } from '../../shared/ui/badge/status-badge';
import { Button } from '../../shared/ui/button/button';
import { Note } from '../../shared/ui/card/note';
import { Check } from '../../shared/ui/choice/check';
import { FilePicker } from '../../shared/ui/file-picker/file-picker';
import { PageHeader } from '../../shared/ui/page-header/page-header';
import { Progress } from '../../shared/ui/progress/progress';
import { PublicKeyList } from '../../shared/ui/public-key-list/public-key-list';
import { Segmented, SegmentedOption } from '../../shared/ui/segmented/segmented';
import { connectionAddress, connectionDirectory } from './connection-summary';
import { KeysDialog } from './keys-dialog';

type Phase = 'confirm' | 'running' | 'done' | 'cancelled' | 'failed';
type RecipientMode = 'keys' | 'file';
type StepState = 'done' | 'current' | 'waiting';
type Translate = (key: string) => string;

interface StageStep {
  readonly stage: BackupStage;
  readonly state: StepState;
}

const EXTENSIONS: Record<DatabaseEngine, string> = {
  postgresql: '.dump',
  mysql: '.sql',
  mariadb: '.sql',
  mongodb: '.archive',
  sqlite: '.sqlite3',
};

@Component({
  selector: 'app-new-backup-page',
  imports: [
    Alert,
    Button,
    Check,
    ErrorAlert,
    FilePicker,
    FileSizePipe,
    KeysDialog,
    Note,
    PageHeader,
    Progress,
    PublicKeyList,
    RouterLink,
    Segmented,
    StatusBadge,
    TranslocoDirective,
  ],
  host: { class: 'flex flex-col gap-7' },
  templateUrl: './new-backup-page.html',
})
export class NewBackupPage {
  private readonly backend = inject(BACKEND);
  private readonly destroyRef = inject(DestroyRef);

  readonly connection = input<string>();

  protected readonly engines = ENGINE_LABELS;
  protected readonly address = connectionAddress;
  protected readonly connections = rxResource({ stream: () => this.backend.listConnections() });
  protected readonly settings = rxResource({ stream: () => this.backend.getSettings() });

  protected readonly compress = signal(false);
  protected readonly encrypt = signal(false);
  protected readonly recipientMode = signal<RecipientMode>('keys');
  protected readonly recipients = signal<readonly string[]>([]);
  protected readonly recipientsFile = signal<string | null>(null);
  protected readonly fileError = signal<unknown>(null);
  protected readonly keysOpen = signal(false);

  protected readonly phase = signal<Phase>('confirm');
  protected readonly job = signal<string | null>(null);
  protected readonly queued = signal(false);
  protected readonly stage = signal<BackupStage | null>(null);
  protected readonly written = signal(0);
  protected readonly result = signal<BackupResult | null>(null);
  protected readonly failure = signal<unknown>(null);
  protected readonly cancelling = signal(false);
  protected readonly cancelError = signal<unknown>(null);

  protected readonly selected = computed(() =>
    this.connections.hasValue()
      ? (this.connections.value().find(({ name }) => name === this.connection()) ?? null)
      : null,
  );

  protected readonly compresses = computed(
    () => this.compress() && this.selected()?.engine !== 'postgresql',
  );

  protected readonly missingRecipient = computed(() => {
    if (!this.encrypt()) {
      return false;
    }
    return this.recipientMode() === 'keys'
      ? this.recipients().length === 0
      : this.recipientsFile() === null;
  });

  protected readonly destination = computed(() => {
    const selected = this.selected();
    if (!selected || !this.settings.hasValue()) {
      return null;
    }
    const directory = connectionDirectory(this.settings.value().backupDirectory, selected.name);
    const compressed = this.compresses() ? '.zst' : '';
    const encrypted = this.encrypt() ? '.age' : '';
    return `${directory}*${EXTENSIONS[selected.engine]}${compressed}${encrypted}`;
  });

  protected readonly steps = computed<readonly StageStep[]>(() => {
    const stages: BackupStage[] = [
      'connection_validated',
      'dump',
      ...(this.compresses() ? (['compression'] as const) : []),
      ...(this.encrypt() ? (['encryption'] as const) : []),
      'checksum',
      'published',
    ];
    const current = this.stage();
    const reached = current ? stages.indexOf(current) : -1;
    const finished = this.phase() === 'done';
    return stages.map((stage, index) => ({
      stage,
      state: finished || index < reached ? 'done' : index === reached ? 'current' : 'waiting',
    }));
  });

  protected recipientOptions(t: Translate): readonly SegmentedOption<RecipientMode>[] {
    return [
      { value: 'keys', label: t('backups.confirm.keysMode') },
      { value: 'file', label: t('backups.confirm.fileMode') },
    ];
  }

  protected stageKey(stage: BackupStage): string {
    const name = stage === 'dump' && this.selected()?.engine === 'sqlite' ? 'copy' : stage;
    return `backups.progress.stages.${name}`;
  }

  protected chooseRecipientsFile(): void {
    this.fileError.set(null);
    this.backend
      .chooseFile()
      .pipe(takeUntilDestroyed(this.destroyRef))
      .subscribe({
        next: (path) => {
          if (path) {
            this.recipientsFile.set(path);
          }
        },
        error: (error: unknown) => this.fileError.set(error),
      });
  }

  protected addRecipient(key: string): void {
    this.recipientMode.set('keys');
    this.recipients.update((keys) => (keys.includes(key) ? keys : [...keys, key]));
  }

  protected start(): void {
    const connection = this.selected();
    if (!connection || this.missingRecipient() || this.phase() === 'running') {
      return;
    }
    const byKeys = this.encrypt() && this.recipientMode() === 'keys';
    const byFile = this.encrypt() && this.recipientMode() === 'file';
    this.job.set(null);
    this.queued.set(false);
    this.stage.set(null);
    this.written.set(0);
    this.result.set(null);
    this.failure.set(null);
    this.cancelling.set(false);
    this.cancelError.set(null);
    this.phase.set('running');
    this.backend
      .startBackup({
        connection: connection.name,
        compress: this.compresses(),
        recipients: byKeys ? this.recipients() : [],
        recipientsFile: byFile ? this.recipientsFile() : null,
      })
      .pipe(takeUntilDestroyed(this.destroyRef))
      .subscribe({
        next: (update) => {
          switch (update.kind) {
            case 'job':
              this.job.set(update.id);
              this.queued.set(update.state === 'queued');
              break;
            case 'stage':
              this.stage.set(update.stage);
              break;
            case 'bytes':
              this.written.set(update.written);
              break;
            case 'done':
              this.result.set(update.result);
              this.phase.set('done');
              break;
          }
        },
        error: (error: unknown) => {
          this.failure.set(error);
          const cancelled = error instanceof AppError && error.code === 'cancelled';
          this.phase.set(cancelled ? 'cancelled' : 'failed');
        },
      });
  }

  protected cancel(): void {
    const job = this.job();
    if (!job) {
      return;
    }
    this.cancelling.set(true);
    this.cancelError.set(null);
    this.backend
      .cancelBackup(job)
      .pipe(takeUntilDestroyed(this.destroyRef))
      .subscribe({
        next: (accepted) => this.cancelling.set(accepted),
        error: (error: unknown) => {
          this.cancelling.set(false);
          this.cancelError.set(error);
        },
      });
  }

  protected edit(): void {
    this.phase.set('confirm');
  }
}
