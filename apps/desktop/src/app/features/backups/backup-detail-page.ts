import { Component, DestroyRef, computed, inject, input, signal } from '@angular/core';
import { rxResource, takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { RouterLink } from '@angular/router';
import { TranslocoDirective } from '@jsverse/transloco';
import { BACKEND } from '../../core/backend/backend';
import { AppError, Verification } from '../../core/backend/backend.models';
import { OperationStatusBadge } from '../../shared/operations/operation-status';
import { DateTimePipe, FileSizePipe } from '../../shared/pipes/format.pipes';
import { ErrorAlert } from '../../shared/ui/alert/error-alert';
import { StatusBadge } from '../../shared/ui/badge/status-badge';
import { Tag } from '../../shared/ui/badge/tag';
import { Button } from '../../shared/ui/button/button';
import { Note } from '../../shared/ui/card/note';
import { FilePicker } from '../../shared/ui/file-picker/file-picker';
import { Control } from '../../shared/ui/field/control';
import { Field } from '../../shared/ui/field/field';
import { PageHeader } from '../../shared/ui/page-header/page-header';
import { nextTransferId } from '../../shared/utils/transfer-id';

@Component({
  selector: 'app-backup-detail-page',
  imports: [
    Button,
    Control,
    DateTimePipe,
    ErrorAlert,
    Field,
    FilePicker,
    FileSizePipe,
    Note,
    OperationStatusBadge,
    PageHeader,
    RouterLink,
    StatusBadge,
    Tag,
    TranslocoDirective,
  ],
  host: { class: 'flex flex-col gap-7' },
  templateUrl: './backup-detail-page.html',
})
export class BackupDetailPage {
  private readonly backend = inject(BACKEND);
  private readonly destroyRef = inject(DestroyRef);

  readonly id = input.required<string>();
  readonly connection = input<string>();

  protected readonly artifacts = rxResource({
    params: () => this.connection(),
    stream: ({ params }) => this.backend.listArtifacts(params),
  });
  protected readonly identity = signal<string | null>(null);
  protected readonly verifying = signal(false);
  protected readonly verification = signal<Verification | null>(null);
  protected readonly verifyError = signal<unknown>(null);

  protected readonly remotes = rxResource({ stream: () => this.backend.listRemotes() });
  protected readonly chosenRemote = signal<string | null>(null);
  protected readonly uploading = signal(false);
  protected readonly transfer = signal<string | null>(null);
  protected readonly uploadCancelled = signal(false);
  protected readonly uploadedTo = signal<string | null>(null);
  protected readonly uploadError = signal<unknown>(null);

  protected readonly remote = computed(() =>
    this.remotes.hasValue()
      ? (this.chosenRemote() ?? this.remotes.value()[0]?.name ?? null)
      : null,
  );
  protected readonly alreadySent = computed(() => {
    const error = this.uploadError();
    return error instanceof AppError && error.params['reason'] === 'exists';
  });

  protected readonly artifact = computed(() =>
    this.artifacts.hasValue()
      ? (this.artifacts.value().find(({ id }) => id === this.id()) ?? null)
      : null,
  );

  protected readonly published = computed(() => {
    const artifact = this.artifact();
    return !!artifact?.file && (artifact.status === 'verified' || artifact.status === 'completed');
  });

  protected readonly failure = computed(() => {
    const code = this.artifact()?.errorCode;
    return code ? new AppError(code) : null;
  });

  protected upload(): void {
    const remote = this.remote();
    if (!remote || this.uploading()) {
      return;
    }
    const transfer = nextTransferId();
    this.transfer.set(transfer);
    this.uploadCancelled.set(false);
    this.uploading.set(true);
    this.uploadedTo.set(null);
    this.uploadError.set(null);
    this.backend
      .uploadBackup(remote, this.id(), transfer)
      .pipe(takeUntilDestroyed(this.destroyRef))
      .subscribe({
        next: () => {
          this.uploading.set(false);
          this.uploadedTo.set(remote);
        },
        error: (error: unknown) => {
          this.uploading.set(false);
          if (error instanceof AppError && error.code === 'cancelled') {
            this.uploadCancelled.set(true);
          } else {
            this.uploadError.set(error);
          }
        },
      });
  }

  protected cancelUpload(): void {
    const transfer = this.transfer();
    if (!transfer) {
      return;
    }
    this.backend
      .cancelTransfer(transfer)
      .pipe(takeUntilDestroyed(this.destroyRef))
      .subscribe({ error: (error: unknown) => this.uploadError.set(error) });
  }

  protected chooseIdentity(): void {
    this.backend
      .chooseFile()
      .pipe(takeUntilDestroyed(this.destroyRef))
      .subscribe({
        next: (path) => {
          if (path) {
            this.identity.set(path);
            this.verifyError.set(null);
          }
        },
        error: (error: unknown) => this.verifyError.set(error),
      });
  }

  protected verify(): void {
    if (this.verifying()) {
      return;
    }
    this.verifying.set(true);
    this.verification.set(null);
    this.verifyError.set(null);
    this.backend
      .verifyBackup(this.id(), this.artifact()?.encrypted ? this.identity() : null)
      .pipe(takeUntilDestroyed(this.destroyRef))
      .subscribe({
        next: (verification) => {
          this.verifying.set(false);
          this.verification.set(verification);
        },
        error: (error: unknown) => {
          this.verifying.set(false);
          this.verifyError.set(error);
        },
      });
  }
}
