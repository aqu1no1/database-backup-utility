import { Component, DestroyRef, inject, model, output, signal } from '@angular/core';
import { takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { TranslocoDirective } from '@jsverse/transloco';
import { BACKEND } from '../../core/backend/backend';
import { AppError } from '../../core/backend/backend.models';
import { Alert } from '../../shared/ui/alert/alert';
import { ErrorAlert } from '../../shared/ui/alert/error-alert';
import { StatusBadge } from '../../shared/ui/badge/status-badge';
import { Button } from '../../shared/ui/button/button';
import { Dialog } from '../../shared/ui/dialog/dialog';
import { FilePicker } from '../../shared/ui/file-picker/file-picker';
import { Segmented, SegmentedOption } from '../../shared/ui/segmented/segmented';

type KeysAction = 'generate' | 'show';
type Translate = (key: string) => string;

@Component({
  selector: 'app-keys-dialog',
  imports: [
    Alert,
    Button,
    Dialog,
    ErrorAlert,
    FilePicker,
    Segmented,
    StatusBadge,
    TranslocoDirective,
  ],
  templateUrl: './keys-dialog.html',
})
export class KeysDialog {
  private readonly backend = inject(BACKEND);
  private readonly destroyRef = inject(DestroyRef);

  readonly open = model(false);
  readonly useKey = output<string>();

  protected readonly action = signal<KeysAction>('generate');
  protected readonly path = signal<string | null>(null);
  protected readonly keys = signal<readonly string[]>([]);
  protected readonly copied = signal<string | null>(null);
  protected readonly busy = signal(false);
  protected readonly error = signal<unknown>(null);

  protected options(t: Translate): readonly SegmentedOption<KeysAction>[] {
    return [
      { value: 'generate', label: t('keys.generate') },
      { value: 'show', label: t('keys.show') },
    ];
  }

  protected selectAction(action: KeysAction): void {
    this.action.set(action);
    this.reset();
  }

  protected toggle(open: boolean): void {
    this.open.set(open);
    if (!open) {
      this.reset();
    }
  }

  protected choosePath(): void {
    const generating = this.action() === 'generate';
    const choice = generating ? this.backend.chooseSaveFile() : this.backend.chooseFile();
    choice.pipe(takeUntilDestroyed(this.destroyRef)).subscribe({
      next: (path) => {
        if (!path) {
          return;
        }
        this.reset();
        this.path.set(path);
        if (!generating) {
          this.show(path);
        }
      },
      error: (error: unknown) => this.error.set(error),
    });
  }

  protected generate(): void {
    const path = this.path();
    if (!path || this.busy()) {
      return;
    }
    this.busy.set(true);
    this.error.set(null);
    this.backend
      .generateKey(path)
      .pipe(takeUntilDestroyed(this.destroyRef))
      .subscribe({
        next: (key) => this.finish([key]),
        error: (error: unknown) => this.fail(error),
      });
  }

  protected copy(key: string): void {
    navigator.clipboard.writeText(key).then(
      () => this.copied.set(key),
      () => this.copied.set(null),
    );
  }

  protected use(key: string): void {
    this.useKey.emit(key);
    this.toggle(false);
  }

  protected fileExists(): boolean {
    const error = this.error();
    return error instanceof AppError && error.params['reason'] === 'exists';
  }

  private show(path: string): void {
    this.busy.set(true);
    this.backend
      .publicKeys(path)
      .pipe(takeUntilDestroyed(this.destroyRef))
      .subscribe({
        next: (keys) => this.finish(keys),
        error: (error: unknown) => this.fail(error),
      });
  }

  private finish(keys: readonly string[]): void {
    this.busy.set(false);
    this.keys.set(keys);
  }

  private fail(error: unknown): void {
    this.busy.set(false);
    this.error.set(error);
  }

  private reset(): void {
    this.path.set(null);
    this.keys.set([]);
    this.copied.set(null);
    this.error.set(null);
  }
}
