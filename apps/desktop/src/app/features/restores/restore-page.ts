import {
  Component,
  DestroyRef,
  computed,
  inject,
  input,
  linkedSignal,
  signal,
} from '@angular/core';
import { rxResource, takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { Router, RouterLink } from '@angular/router';
import { TranslocoDirective } from '@jsverse/transloco';
import { Subscription } from 'rxjs';
import { BACKEND } from '../../core/backend/backend';
import {
  AppError,
  ENGINE_LABELS,
  RestoreDestination,
  RestoreResult,
  RestoreStage,
  Verification,
} from '../../core/backend/backend.models';
import { DateTimePipe, DurationPipe, FileSizePipe } from '../../shared/pipes/format.pipes';
import { Alert } from '../../shared/ui/alert/alert';
import { ErrorAlert } from '../../shared/ui/alert/error-alert';
import { StatusBadge } from '../../shared/ui/badge/status-badge';
import { Tag } from '../../shared/ui/badge/tag';
import { Button } from '../../shared/ui/button/button';
import { MetricCard } from '../../shared/ui/card/metric-card';
import { Note } from '../../shared/ui/card/note';
import { OptionCard } from '../../shared/ui/choice/option-card';
import { Control } from '../../shared/ui/field/control';
import { Field } from '../../shared/ui/field/field';
import { FilePicker } from '../../shared/ui/file-picker/file-picker';
import { PageHeader } from '../../shared/ui/page-header/page-header';
import { Progress } from '../../shared/ui/progress/progress';
import { Step, Stepper } from '../../shared/ui/stepper/stepper';
import { originName, suggestedTarget, targetAddress } from './restore-target';

type WizardStep = 'backup' | 'destination' | 'confirm' | 'run';
type Phase = 'running' | 'done' | 'cancelled' | 'failed';
type Translate = (key: string) => string;

const STEPS: readonly WizardStep[] = ['backup', 'destination', 'confirm', 'run'];

@Component({
  selector: 'app-restore-page',
  imports: [
    Alert,
    Button,
    Control,
    DateTimePipe,
    DurationPipe,
    ErrorAlert,
    Field,
    FilePicker,
    FileSizePipe,
    MetricCard,
    Note,
    OptionCard,
    PageHeader,
    Progress,
    RouterLink,
    StatusBadge,
    Stepper,
    Tag,
    TranslocoDirective,
  ],
  host: { class: 'flex flex-col gap-7' },
  templateUrl: './restore-page.html',
})
export class RestorePage {
  private readonly backend = inject(BACKEND);
  private readonly destroyRef = inject(DestroyRef);
  private readonly router = inject(Router);

  readonly connection = input<string>();
  readonly backup = input<string>();

  protected readonly engines = ENGINE_LABELS;
  protected readonly connections = rxResource({ stream: () => this.backend.listConnections() });
  protected readonly capabilities = rxResource({ stream: () => this.backend.listCapabilities() });

  protected readonly selected = computed(() => {
    if (!this.connections.hasValue()) {
      return null;
    }
    const items = this.connections.value();
    const requested = this.connection();
    return requested ? (items.find(({ name }) => name === requested) ?? null) : (items[0] ?? null);
  });

  protected readonly artifacts = rxResource({
    params: () => this.selected()?.name,
    stream: ({ params }) => this.backend.listArtifacts(params),
  });

  protected readonly restorable = computed(() =>
    this.artifacts.hasValue()
      ? this.artifacts.value().filter(({ file, status }) => file !== null && status === 'verified')
      : [],
  );

  protected readonly backupId = linkedSignal(() => {
    const requested = this.backup();
    const items = this.restorable();
    return requested
      ? (items.find(({ id }) => id === requested)?.id ?? null)
      : (items[0]?.id ?? null);
  });

  protected readonly artifact = computed(
    () => this.restorable().find(({ id }) => id === this.backupId()) ?? null,
  );

  protected readonly unavailable = computed(() => {
    const requested = this.backup();
    return requested && this.artifacts.hasValue() && !this.artifact() ? requested : null;
  });

  protected readonly step = signal<WizardStep>('backup');
  protected readonly identity = signal<string | null>(null);
  protected readonly checking = signal(false);
  protected readonly checked = signal<Verification | null>(null);
  protected readonly checkError = signal<unknown>(null);

  protected readonly destination = signal<RestoreDestination['kind']>('separate');
  protected readonly target = linkedSignal(() => {
    const connection = this.selected();
    return connection ? suggestedTarget(connection) : '';
  });
  protected readonly targetError = signal<'exists' | 'invalid' | null>(null);
  protected readonly pickError = signal<unknown>(null);
  protected readonly confirmation = signal('');

  protected readonly phase = signal<Phase>('running');
  protected readonly job = signal<string | null>(null);
  protected readonly queued = signal(false);
  protected readonly stage = signal<RestoreStage | null>(null);
  protected readonly result = signal<RestoreResult | null>(null);
  protected readonly failure = signal<unknown>(null);
  protected readonly cancelling = signal(false);
  protected readonly cancelError = signal<unknown>(null);

  private checkRequest: Subscription | null = null;

  protected readonly origin = computed(() => {
    const connection = this.selected();
    return connection ? originName(connection) : '';
  });

  protected readonly previousPattern = computed(() =>
    this.selected()?.engine === 'sqlite'
      ? `${this.origin()}.previous-…`
      : `${this.origin()}__previous_…`,
  );

  protected readonly recreates = computed(() => {
    const engine = this.selected()?.engine;
    return engine === 'mysql' || engine === 'mariadb' || engine === 'mongodb';
  });

  protected readonly canOverwrite = computed(() => {
    const engine = this.selected()?.engine;
    return (
      this.capabilities.hasValue() &&
      this.capabilities
        .value()
        .some(
          (item) =>
            item.engine === engine &&
            item.capabilities.some(
              ({ operation, support }) =>
                operation === 'restore_overwrite' && support === 'supported',
            ),
        )
    );
  });

  protected readonly address = computed(() => {
    const connection = this.selected();
    if (!connection) {
      return '';
    }
    if (this.destination() === 'overwrite') {
      return connection.engine === 'sqlite'
        ? connection.path
        : targetAddress(connection, connection.database);
    }
    return targetAddress(connection, this.target().trim());
  });

  protected readonly confirmed = computed(() => this.confirmation() === this.origin());

  protected readonly invalidIdentity = computed(() => {
    const error = this.checkError();
    return error instanceof AppError && error.params['field'] === 'identity';
  });

  protected readonly failureReason = computed(() => {
    const error = this.failure();
    return error instanceof AppError ? (error.params['reason'] ?? null) : null;
  });

  protected steps(t: Translate): readonly Step[] {
    const current = STEPS.indexOf(this.step());
    const finished = this.step() === 'run' && this.phase() === 'done';
    return STEPS.map((step, index) => ({
      label: t(`restores.steps.${step}`),
      state: finished || index < current ? 'done' : index === current ? 'current' : 'next',
    }));
  }

  protected selectConnection(event: Event): void {
    const connection = (event.target as HTMLSelectElement).value;
    this.resetCheck();
    this.identity.set(null);
    this.destination.set('separate');
    this.targetError.set(null);
    void this.router.navigate(['/restores'], { queryParams: { connection } });
  }

  protected selectBackup(id: string): void {
    this.backupId.set(id);
    this.identity.set(null);
    this.resetCheck();
  }

  protected chooseIdentity(): void {
    this.backend
      .chooseFile()
      .pipe(takeUntilDestroyed(this.destroyRef))
      .subscribe({
        next: (path) => {
          if (path) {
            this.identity.set(path);
            this.check(false);
          }
        },
        error: (error: unknown) => this.checkError.set(error),
      });
  }

  protected continueFromBackup(): void {
    if (this.checked()) {
      this.step.set('destination');
    } else {
      this.check(true);
    }
  }

  protected chooseTarget(): void {
    this.pickError.set(null);
    this.backend
      .chooseSaveFile()
      .pipe(takeUntilDestroyed(this.destroyRef))
      .subscribe({
        next: (path) => {
          if (path) {
            this.setTarget(path);
          }
        },
        error: (error: unknown) => this.pickError.set(error),
      });
  }

  protected setTarget(target: string): void {
    this.target.set(target);
    this.targetError.set(null);
  }

  protected typeTarget(event: Event): void {
    this.setTarget((event.target as HTMLInputElement).value);
  }

  protected typeConfirmation(event: Event): void {
    this.confirmation.set((event.target as HTMLInputElement).value);
  }

  protected continueFromDestination(): void {
    if (this.destination() === 'separate') {
      this.start({ kind: 'separate', target: this.target().trim() });
      return;
    }
    this.confirmation.set('');
    this.step.set('confirm');
  }

  protected overwrite(event: Event): void {
    event.preventDefault();
    if (this.confirmed()) {
      this.start({ kind: 'overwrite', confirmation: this.confirmation() });
    }
  }

  protected cancel(): void {
    const job = this.job();
    if (!job) {
      return;
    }
    this.cancelling.set(true);
    this.cancelError.set(null);
    this.backend
      .cancelRestore(job)
      .pipe(takeUntilDestroyed(this.destroyRef))
      .subscribe({
        next: (accepted) => this.cancelling.set(accepted),
        error: (error: unknown) => {
          this.cancelling.set(false);
          this.cancelError.set(error);
        },
      });
  }

  private resetCheck(): void {
    this.checkRequest?.unsubscribe();
    this.checkRequest = null;
    this.checking.set(false);
    this.checked.set(null);
    this.checkError.set(null);
  }

  private check(advance: boolean): void {
    const connection = this.selected();
    const artifact = this.artifact();
    if (!connection || !artifact) {
      return;
    }
    this.resetCheck();
    this.checking.set(true);
    this.checkRequest = this.backend
      .checkRestore(connection.name, artifact.id, artifact.encrypted ? this.identity() : null)
      .pipe(takeUntilDestroyed(this.destroyRef))
      .subscribe({
        next: (verification) => {
          this.checking.set(false);
          this.checked.set(verification);
          if (advance) {
            this.step.set('destination');
          }
        },
        error: (error: unknown) => {
          this.checking.set(false);
          this.checkError.set(error);
        },
      });
  }

  private start(destination: RestoreDestination): void {
    const connection = this.selected();
    const artifact = this.artifact();
    if (!connection || !artifact) {
      return;
    }
    this.job.set(null);
    this.queued.set(false);
    this.stage.set(null);
    this.result.set(null);
    this.failure.set(null);
    this.targetError.set(null);
    this.cancelling.set(false);
    this.cancelError.set(null);
    this.phase.set('running');
    this.step.set('run');
    this.backend
      .startRestore({
        connection: connection.name,
        backup: artifact.id,
        identity: artifact.encrypted ? this.identity() : null,
        destination,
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
            case 'done':
              this.result.set(update.result);
              this.phase.set('done');
              break;
          }
        },
        error: (error: unknown) => this.fail(error),
      });
  }

  private fail(error: unknown): void {
    if (error instanceof AppError && error.params['field'] === 'target') {
      const reason = error.params['reason'];
      if (reason !== 'definer' && this.destination() === 'separate') {
        this.targetError.set(reason === 'exists' ? 'exists' : 'invalid');
        this.step.set('destination');
        return;
      }
    }
    this.failure.set(error);
    const cancelled = error instanceof AppError && error.code === 'cancelled';
    this.phase.set(cancelled ? 'cancelled' : 'failed');
  }
}
