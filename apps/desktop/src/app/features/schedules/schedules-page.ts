import { Component, inject, signal } from '@angular/core';
import { rxResource } from '@angular/core/rxjs-interop';
import { TranslocoDirective } from '@jsverse/transloco';
import { BACKEND } from '../../core/backend/backend';
import { RunStatus, Schedule, WEEKDAYS } from '../../core/backend/backend.models';
import { DateTimePipe } from '../../shared/pipes/format.pipes';
import { ErrorAlert } from '../../shared/ui/alert/error-alert';
import { StatusBadge, StatusTone } from '../../shared/ui/badge/status-badge';
import { Button } from '../../shared/ui/button/button';
import { Note } from '../../shared/ui/card/note';
import { PageHeader } from '../../shared/ui/page-header/page-header';

const TONES: Record<RunStatus, StatusTone> = {
  queued: 'planned',
  running: 'running',
  succeeded: 'success',
  failed: 'danger',
  canceled: 'warning',
};

/**
 * Agendamentos (A1): próxima execução, último resultado e chave para pausar. A criação e a
 * instalação do timer são feitas pela CLI.
 */
@Component({
  selector: 'app-schedules-page',
  imports: [Button, DateTimePipe, ErrorAlert, Note, PageHeader, StatusBadge, TranslocoDirective],
  host: { class: 'flex flex-col gap-7' },
  templateUrl: './schedules-page.html',
})
export class SchedulesPage {
  private readonly backend = inject(BACKEND);

  protected readonly tones = TONES;
  protected readonly allDays = WEEKDAYS.length;
  protected readonly commands = [
    'dbu schedule add noite development --at 02:30',
    'dbu schedule install',
  ];
  protected readonly schedules = rxResource({ stream: () => this.backend.listSchedules() });
  protected readonly saving = signal(false);
  protected readonly saveError = signal<unknown>(null);

  protected toggle(schedule: Schedule, event: Event): void {
    const input = event.target as HTMLInputElement;
    this.saving.set(true);
    this.saveError.set(null);
    this.backend.setScheduleEnabled(schedule.name, input.checked).subscribe({
      next: (schedules) => {
        this.schedules.set(schedules);
        this.saving.set(false);
      },
      error: (error: unknown) => {
        input.checked = schedule.enabled;
        this.saveError.set(error);
        this.saving.set(false);
      },
    });
  }
}
