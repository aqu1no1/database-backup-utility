import { Component, DestroyRef, inject, signal } from '@angular/core';
import { rxResource, takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { FormControl, FormGroup, ReactiveFormsModule, Validators } from '@angular/forms';
import { TranslocoDirective } from '@jsverse/transloco';
import { BACKEND } from '../../core/backend/backend';
import { AppError } from '../../core/backend/backend.models';
import { ErrorAlert } from '../../shared/ui/alert/error-alert';
import { StatusBadge } from '../../shared/ui/badge/status-badge';
import { Button } from '../../shared/ui/button/button';
import { Dialog } from '../../shared/ui/dialog/dialog';
import { Control } from '../../shared/ui/field/control';
import { Field } from '../../shared/ui/field/field';

type Translate = (key: string) => string;
type FieldName =
  | 'name'
  | 'bucket'
  | 'region'
  | 'prefix'
  | 'endpoint'
  | 'accessKeyId'
  | 'secretAccessKey';

const NAME_PATTERN = /^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$/;
const DEFAULT_PREFIX = 'database-backup-utility';

function required(value = ''): FormControl<string> {
  return new FormControl(value, { nonNullable: true, validators: [Validators.required] });
}

/**
 * Armazenamentos S3 nas Configurações: lista, testa, adiciona e remove com confirmação. A chave
 * secreta vai para o keychain pelo backend e nunca volta à tela. Remover não apaga nada do bucket.
 */
@Component({
  selector: 'app-remotes-section',
  imports: [
    Button,
    Control,
    Dialog,
    ErrorAlert,
    Field,
    ReactiveFormsModule,
    StatusBadge,
    TranslocoDirective,
  ],
  templateUrl: './remotes-section.html',
})
export class RemotesSection {
  private readonly backend = inject(BACKEND);
  private readonly destroyRef = inject(DestroyRef);

  protected readonly form = new FormGroup({
    name: new FormControl('', {
      nonNullable: true,
      validators: [Validators.required, Validators.pattern(NAME_PATTERN)],
    }),
    bucket: required(),
    region: required(),
    prefix: required(DEFAULT_PREFIX),
    endpoint: new FormControl('', { nonNullable: true }),
    accessKeyId: required(),
    secretAccessKey: required(),
  });

  protected readonly remotes = rxResource({ stream: () => this.backend.listRemotes() });
  protected readonly adding = signal(false);
  protected readonly submitted = signal(false);
  protected readonly busy = signal(false);
  protected readonly serverField = signal<{ field: string; reason?: string } | null>(null);
  protected readonly saveError = signal<unknown>(null);
  protected readonly tested = signal<string | null>(null);
  protected readonly testError = signal<unknown>(null);
  protected readonly removing = signal<string | null>(null);
  protected readonly confirmOpen = signal(false);
  protected readonly inUse = signal(false);
  protected readonly removeError = signal<unknown>(null);

  protected fieldError(field: FieldName, t: Translate): string | null {
    const server = this.serverField();
    if (server?.field === field) {
      return t(server.reason === 'exists' ? 'errors.exists' : 'errors.' + field);
    }
    const control = this.form.controls[field];
    if (!this.submitted() || control.valid) {
      return null;
    }
    return t(control.hasError('required') ? 'errors.required' : 'errors.' + field);
  }

  protected open(): void {
    this.clearMessages();
    this.adding.set(true);
  }

  protected cancel(): void {
    this.form.reset();
    this.submitted.set(false);
    this.clearMessages();
    this.adding.set(false);
  }

  protected submit(test: boolean): void {
    this.submitted.set(true);
    this.clearMessages();
    if (this.form.invalid || this.busy()) {
      return;
    }
    const value = this.form.getRawValue();
    this.busy.set(true);
    this.backend
      .addRemote({
        name: value.name,
        bucket: value.bucket.trim(),
        region: value.region.trim(),
        prefix: value.prefix.trim(),
        endpoint: value.endpoint.trim() || null,
        accessKeyId: value.accessKeyId.trim(),
        secretAccessKey: value.secretAccessKey,
        test,
      })
      .pipe(takeUntilDestroyed(this.destroyRef))
      .subscribe({
        next: (remotes) => {
          this.busy.set(false);
          this.remotes.set(remotes);
          this.cancel();
        },
        error: (error: unknown) => {
          this.busy.set(false);
          const field = error instanceof AppError ? error.params['field'] : undefined;
          if (error instanceof AppError && field) {
            this.serverField.set({ field, reason: error.params['reason'] });
          } else {
            this.saveError.set(error);
          }
        },
      });
  }

  protected test(name: string): void {
    this.clearMessages();
    this.busy.set(true);
    this.backend
      .testRemote(name)
      .pipe(takeUntilDestroyed(this.destroyRef))
      .subscribe({
        next: () => {
          this.busy.set(false);
          this.tested.set(name);
        },
        error: (error: unknown) => {
          this.busy.set(false);
          this.testError.set(error);
        },
      });
  }

  protected askRemove(name: string): void {
    this.clearMessages();
    this.removing.set(name);
    this.confirmOpen.set(true);
  }

  protected confirmRemove(): void {
    const name = this.removing();
    if (!name) {
      return;
    }
    this.confirmOpen.set(false);
    this.backend
      .removeRemote(name)
      .pipe(takeUntilDestroyed(this.destroyRef))
      .subscribe({
        next: (remotes) => this.remotes.set(remotes),
        error: (error: unknown) => {
          if (error instanceof AppError && error.params['reason'] === 'in_use') {
            this.inUse.set(true);
          } else {
            this.removeError.set(error);
          }
        },
      });
  }

  private clearMessages(): void {
    this.serverField.set(null);
    this.saveError.set(null);
    this.tested.set(null);
    this.testError.set(null);
    this.inUse.set(false);
    this.removeError.set(null);
  }
}
