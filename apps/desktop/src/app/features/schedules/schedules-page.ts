import { Component, inject, signal } from '@angular/core';
import { rxResource } from '@angular/core/rxjs-interop';
import { RouterLink } from '@angular/router';
import { TranslocoDirective } from '@jsverse/transloco';
import { BACKEND } from '../../core/backend/backend';
import { RunStatus, Schedule, WEEKDAYS } from '../../core/backend/backend.models';
import { DateTimePipe } from '../../shared/pipes/format.pipes';
import { ErrorAlert } from '../../shared/ui/alert/error-alert';
import { StatusBadge, StatusTone } from '../../shared/ui/badge/status-badge';
import { Button } from '../../shared/ui/button/button';
import { Note } from '../../shared/ui/card/note';
import { Dialog } from '../../shared/ui/dialog/dialog';
import { PageHeader } from '../../shared/ui/page-header/page-header';

const TONES: Record<RunStatus, StatusTone> = {
  queued: 'planned',
  running: 'running',
  succeeded: 'success',
  failed: 'danger',
  canceled: 'warning',
};

/**
 * Agendamentos (A1): próxima execução, último resultado, chave para pausar e remoção com
 * confirmação. Leva à criação e ativa ou desativa o timer do sistema que executa os agendamentos.
 */
@Component({
  selector: 'app-schedules-page',
  imports: [
    Button,
    DateTimePipe,
    Dialog,
    ErrorAlert,
    Note,
    PageHeader,
    RouterLink,
    StatusBadge,
    TranslocoDirective,
  ],
  host: { class: 'flex flex-col gap-7' },
  templateUrl: './schedules-page.html',
})
export class SchedulesPage {
  private readonly backend = inject(BACKEND);

  protected readonly tones = TONES;
  protected readonly allDays = WEEKDAYS.length;
  protected readonly schedules = rxResource({ stream: () => this.backend.listSchedules() });
  protected readonly timer = rxResource({ stream: () => this.backend.getTimer() });
  protected readonly savingTimer = signal(false);
  protected readonly timerError = signal<unknown>(null);
  protected readonly saving = signal(false);
  protected readonly saveError = signal<unknown>(null);

  protected readonly removing = signal<string | null>(null);
  protected readonly confirmOpen = signal(false);

  protected setTimer(enabled: boolean): void {
    this.savingTimer.set(true);
    this.timerError.set(null);
    this.backend.setTimer(enabled).subscribe({
      next: (state) => {
        this.timer.set(state);
        this.savingTimer.set(false);
      },
      error: (error: unknown) => {
        this.timerError.set(error);
        this.savingTimer.set(false);
      },
    });
  }

  protected askRemove(name: string): void {
    this.saveError.set(null);
    this.removing.set(name);
    this.confirmOpen.set(true);
  }

  protected confirmRemove(): void {
    const name = this.removing();
    if (!name) {
      return;
    }
    this.confirmOpen.set(false);
    this.saving.set(true);
    this.backend.removeSchedule(name).subscribe({
      next: (schedules) => {
        this.schedules.set(schedules);
        this.saving.set(false);
      },
      error: (error: unknown) => {
        this.saveError.set(error);
        this.saving.set(false);
      },
    });
  }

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
