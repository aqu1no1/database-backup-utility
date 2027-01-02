import { Component, DestroyRef, computed, inject, signal } from '@angular/core';
import { rxResource, takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { FormControl, FormGroup, ReactiveFormsModule, Validators } from '@angular/forms';
import { RouterLink } from '@angular/router';
import { TranslocoDirective } from '@jsverse/transloco';
import { BACKEND } from '../../core/backend/backend';
import { AppError, RemoteBackup, Retention } from '../../core/backend/backend.models';
import { DateTimePipe, FileSizePipe } from '../../shared/pipes/format.pipes';
import { ErrorAlert } from '../../shared/ui/alert/error-alert';
import { StatusBadge } from '../../shared/ui/badge/status-badge';
import { Button } from '../../shared/ui/button/button';
import { Note } from '../../shared/ui/card/note';
import { Dialog } from '../../shared/ui/dialog/dialog';
import { Control } from '../../shared/ui/field/control';
import { Field } from '../../shared/ui/field/field';
import { PageHeader } from '../../shared/ui/page-header/page-header';
import { nextTransferId } from '../../shared/utils/transfer-id';

interface Downloaded {
  readonly id: string;
  readonly name: string;
  readonly connection: string;
}

interface PrunePlan {
  readonly retention: Retention;
  readonly remote: string;
  readonly backups: readonly RemoteBackup[];
}

const DEFAULT_KEEP = 7;

function reasonOf(error: unknown): string | undefined {
  return error instanceof AppError ? error.params['reason'] : undefined;
}

/**
 * Backups que estão num armazenamento S3: lista, baixa para uma conexão do mesmo SGBD, com
 * cancelamento, e limpa os antigos. A limpeza exige prévia e confirmação, e só apaga o que foi
 * mostrado.
 */
@Component({
  selector: 'app-remote-backups-page',
  imports: [
    Button,
    Control,
    DateTimePipe,
    Dialog,
    ErrorAlert,
    Field,
    FileSizePipe,
    Note,
    PageHeader,
    ReactiveFormsModule,
    RouterLink,
    StatusBadge,
    TranslocoDirective,
  ],
  host: { class: 'flex flex-col gap-7' },
  templateUrl: './remote-backups-page.html',
})
export class RemoteBackupsPage {
  private readonly backend = inject(BACKEND);
  private readonly destroyRef = inject(DestroyRef);

  protected readonly remotes = rxResource({ stream: () => this.backend.listRemotes() });
  protected readonly connections = rxResource({ stream: () => this.backend.listConnections() });
  protected readonly chosenRemote = signal<string | null>(null);
  protected readonly remote = computed(() =>
    this.remotes.hasValue()
      ? (this.chosenRemote() ?? this.remotes.value()[0]?.name ?? null)
      : null,
  );
  protected readonly listing = rxResource({
    params: () => this.remote() ?? undefined,
    stream: ({ params }) => this.backend.listRemoteBackups(params),
  });

  protected readonly choosing = signal<RemoteBackup | null>(null);
  protected readonly downloadOpen = signal(false);
  protected readonly chosenConnection = signal<string | null>(null);
  protected readonly candidates = computed(() => {
    const engine = this.choosing()?.engine;
    return this.connections.hasValue()
      ? this.connections.value().filter((connection) => connection.engine === engine)
      : [];
  });
  protected readonly connection = computed(
    () => this.chosenConnection() ?? this.candidates()[0]?.name ?? null,
  );
  protected readonly downloading = signal<{ name: string; transfer: string } | null>(null);
  protected readonly downloaded = signal<Downloaded | null>(null);
  protected readonly downloadCancelled = signal(false);
  protected readonly downloadError = signal<unknown>(null);
  protected readonly alreadyLocal = computed(() => reasonOf(this.downloadError()) === 'exists');

  protected readonly rule = new FormGroup({
    keepLast: new FormControl(DEFAULT_KEEP, {
      nonNullable: true,
      validators: [Validators.required, Validators.min(1), Validators.pattern(/^\d+$/)],
    }),
    olderThanDays: new FormControl<number | null>(null, [
      Validators.min(1),
      Validators.pattern(/^\d+$/),
    ]),
  });
  protected readonly ruleInvalid = signal(false);
  protected readonly pruning = signal(false);
  protected readonly plan = signal<PrunePlan | null>(null);
  protected readonly pruneOpen = signal(false);
  protected readonly pruned = signal<number | null>(null);
  protected readonly pruneError = signal<unknown>(null);
  protected readonly planChanged = computed(() => reasonOf(this.pruneError()) === 'changed');

  constructor() {
    this.rule.valueChanges.pipe(takeUntilDestroyed()).subscribe(() => this.plan.set(null));
  }

  protected selectRemote(name: string): void {
    this.chosenRemote.set(name);
    this.clearDownload();
    this.clearPrune();
  }

  protected askDownload(backup: RemoteBackup): void {
    this.clearDownload();
    this.chosenConnection.set(null);
    this.choosing.set(backup);
    this.downloadOpen.set(true);
  }

  protected download(): void {
    const remote = this.remote();
    const backup = this.choosing();
    const connection = this.connection();
    if (!remote || !backup || !connection || this.downloading()) {
      return;
    }
    const transfer = nextTransferId();
    this.downloadOpen.set(false);
    this.downloading.set({ name: backup.name, transfer });
    this.backend
      .downloadBackup(remote, backup.name, connection, transfer)
      .pipe(takeUntilDestroyed(this.destroyRef))
      .subscribe({
        next: (id) => {
          this.downloading.set(null);
          this.downloaded.set({ id, name: backup.name, connection });
        },
        error: (error: unknown) => {
          this.downloading.set(null);
          if (error instanceof AppError && error.code === 'cancelled') {
            this.downloadCancelled.set(true);
          } else {
            this.downloadError.set(error);
          }
        },
      });
  }

  protected cancelDownload(transfer: string): void {
    this.backend
      .cancelTransfer(transfer)
      .pipe(takeUntilDestroyed(this.destroyRef))
      .subscribe({ error: (error: unknown) => this.downloadError.set(error) });
  }

  protected preview(): void {
    const remote = this.remote();
    this.clearPrune();
    this.ruleInvalid.set(this.rule.invalid);
    if (!remote || this.rule.invalid || this.pruning()) {
      return;
    }
    const { keepLast, olderThanDays } = this.rule.getRawValue();
    const retention = { keepLast: Number(keepLast), olderThanDays: olderThanDays || null };
    this.pruning.set(true);
    this.backend
      .planPrune(remote, retention)
      .pipe(takeUntilDestroyed(this.destroyRef))
      .subscribe({
        next: (backups) => {
          this.pruning.set(false);
          if (this.remote() === remote) {
            this.plan.set({ remote, retention, backups });
          }
        },
        error: (error: unknown) => this.failPrune(error),
      });
  }

  protected prune(): void {
    const plan = this.plan();
    this.pruneOpen.set(false);
    if (!plan || this.pruning()) {
      return;
    }
    const names = plan.backups.map(({ name }) => name);
    this.pruning.set(true);
    this.backend
      .pruneRemote(plan.remote, plan.retention, names)
      .pipe(takeUntilDestroyed(this.destroyRef))
      .subscribe({
        next: () => {
          this.pruning.set(false);
          this.plan.set(null);
          this.pruned.set(names.length);
          this.listing.reload();
        },
        error: (error: unknown) => {
          this.failPrune(error);
          this.listing.reload();
        },
      });
  }

  private failPrune(error: unknown): void {
    this.pruning.set(false);
    this.plan.set(null);
    this.pruneError.set(error);
  }

  private clearDownload(): void {
    this.downloaded.set(null);
    this.downloadCancelled.set(false);
    this.downloadError.set(null);
  }

  private clearPrune(): void {
    this.plan.set(null);
    this.pruned.set(null);
    this.pruneError.set(null);
  }
}
