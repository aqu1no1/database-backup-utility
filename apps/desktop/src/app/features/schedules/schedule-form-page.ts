import { Component, DestroyRef, computed, inject, signal } from '@angular/core';
import { rxResource, takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { FormControl, FormGroup, ReactiveFormsModule, Validators } from '@angular/forms';
import { Router, RouterLink } from '@angular/router';
import { TranslocoDirective } from '@jsverse/transloco';
import { BACKEND } from '../../core/backend/backend';
import { AppError, WEEKDAYS, Weekday } from '../../core/backend/backend.models';
import { ErrorAlert } from '../../shared/ui/alert/error-alert';
import { Button } from '../../shared/ui/button/button';
import { Check } from '../../shared/ui/choice/check';
import { Control } from '../../shared/ui/field/control';
import { Field } from '../../shared/ui/field/field';
import { FilePicker } from '../../shared/ui/file-picker/file-picker';
import { PageHeader } from '../../shared/ui/page-header/page-header';

type Translate = (key: string) => string;
type FieldName = 'name' | 'connection' | 'time' | 'days' | 'remote' | 'recipientsFile';

const NAME_PATTERN = /^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$/;
const DEFAULT_TIME = '02:30';

/**
 * Novo agendamento (A1): conexão, horário no fuso do sistema, dias, proteção do arquivo e envio
 * opcional a um armazenamento S3. Salva pelo backend e volta à lista.
 */
@Component({
  selector: 'app-schedule-form-page',
  imports: [
    Button,
    Check,
    Control,
    ErrorAlert,
    Field,
    FilePicker,
    PageHeader,
    ReactiveFormsModule,
    RouterLink,
    TranslocoDirective,
  ],
  host: { class: 'flex flex-col gap-7' },
  templateUrl: './schedule-form-page.html',
})
export class ScheduleFormPage {
  private readonly backend = inject(BACKEND);
  private readonly router = inject(Router);
  private readonly destroyRef = inject(DestroyRef);

  protected readonly weekdays = WEEKDAYS;
  protected readonly form = new FormGroup({
    name: new FormControl('', {
      nonNullable: true,
      validators: [Validators.required, Validators.pattern(NAME_PATTERN)],
    }),
    connection: new FormControl('', { nonNullable: true, validators: [Validators.required] }),
    time: new FormControl(DEFAULT_TIME, { nonNullable: true, validators: [Validators.required] }),
    remote: new FormControl('', { nonNullable: true }),
  });

  protected readonly connections = rxResource({ stream: () => this.backend.listConnections() });
  protected readonly remotes = rxResource({ stream: () => this.backend.listRemotes() });
  protected readonly days = signal<readonly Weekday[]>(WEEKDAYS);
  protected readonly compress = signal(false);
  protected readonly recipientsFile = signal<string | null>(null);
  protected readonly submitted = signal(false);
  protected readonly saving = signal(false);
  protected readonly serverField = signal<{ field: string; reason?: string } | null>(null);
  protected readonly saveError = signal<unknown>(null);

  protected readonly noConnections = computed(
    () => this.connections.hasValue() && this.connections.value().length === 0,
  );

  protected toggleDay(day: Weekday, checked: boolean): void {
    this.days.update((days) =>
      WEEKDAYS.filter((candidate) => (candidate === day ? checked : days.includes(candidate))),
    );
  }

  protected chooseRecipients(): void {
    this.backend
      .chooseFile()
      .pipe(takeUntilDestroyed(this.destroyRef))
      .subscribe({
        next: (path) => {
          if (path) {
            this.recipientsFile.set(path);
          }
        },
        error: (error: unknown) => this.saveError.set(error),
      });
  }

  protected fieldError(field: FieldName, t: Translate): string | null {
    const server = this.serverField();
    if (server?.field === field) {
      return t(server.reason === 'exists' ? 'errors.exists' : 'errors.' + field);
    }
    if (!this.submitted()) {
      return null;
    }
    if (field === 'days') {
      return this.days().length === 0 ? t('errors.days') : null;
    }
    if (field === 'recipientsFile') {
      return null;
    }
    const control = this.form.controls[field];
    if (control.valid) {
      return null;
    }
    return t(control.hasError('required') ? 'errors.required' : 'errors.' + field);
  }

  protected submit(): void {
    this.submitted.set(true);
    this.serverField.set(null);
    this.saveError.set(null);
    if (this.form.invalid || this.days().length === 0 || this.saving()) {
      return;
    }
    const value = this.form.getRawValue();
    this.saving.set(true);
    this.backend
      .addSchedule({
        name: value.name,
        connection: value.connection,
        time: value.time,
        days: this.days(),
        compress: this.compress(),
        recipientsFile: this.recipientsFile(),
        remote: value.remote || null,
      })
      .pipe(takeUntilDestroyed(this.destroyRef))
      .subscribe({
        next: () => {
          this.saving.set(false);
          void this.router.navigate(['/schedules']);
        },
        error: (error: unknown) => {
          this.saving.set(false);
          const field = error instanceof AppError ? error.params['field'] : undefined;
          if (error instanceof AppError && field && field !== 'timezone') {
            this.serverField.set({ field, reason: error.params['reason'] });
          } else {
            this.saveError.set(error);
          }
        },
      });
  }
}
