import { Component, computed, inject, input } from '@angular/core';
import { rxResource } from '@angular/core/rxjs-interop';
import { Router, RouterLink } from '@angular/router';
import { TranslocoDirective } from '@jsverse/transloco';
import { BACKEND } from '../../core/backend/backend';
import { Artifact, ENGINE_LABELS } from '../../core/backend/backend.models';
import { OperationStatusBadge } from '../../shared/operations/operation-status';
import { DateTimePipe, FileSizePipe } from '../../shared/pipes/format.pipes';
import { ErrorAlert } from '../../shared/ui/alert/error-alert';
import { Tag } from '../../shared/ui/badge/tag';
import { Button } from '../../shared/ui/button/button';
import { InfoCard } from '../../shared/ui/card/info-card';
import { Note } from '../../shared/ui/card/note';
import { Control } from '../../shared/ui/field/control';
import { Field } from '../../shared/ui/field/field';
import { PageHeader } from '../../shared/ui/page-header/page-header';
import { connectionAddress, connectionDirectory } from './connection-summary';

@Component({
  selector: 'app-backups-page',
  imports: [
    Button,
    Control,
    DateTimePipe,
    ErrorAlert,
    Field,
    FileSizePipe,
    InfoCard,
    Note,
    OperationStatusBadge,
    PageHeader,
    RouterLink,
    Tag,
    TranslocoDirective,
  ],
  host: { class: 'flex flex-col gap-7' },
  templateUrl: './backups-page.html',
})
export class BackupsPage {
  private readonly backend = inject(BACKEND);
  private readonly router = inject(Router);

  readonly connection = input<string>();

  protected readonly engines = ENGINE_LABELS;
  protected readonly address = connectionAddress;
  protected readonly connections = rxResource({ stream: () => this.backend.listConnections() });
  protected readonly settings = rxResource({ stream: () => this.backend.getSettings() });

  protected readonly selected = computed(() => {
    if (!this.connections.hasValue()) {
      return null;
    }
    const items = this.connections.value();
    return items.find(({ name }) => name === this.connection()) ?? items[0] ?? null;
  });

  protected readonly artifacts = rxResource({
    params: () => this.selected()?.name,
    stream: ({ params }) => this.backend.listArtifacts(params),
  });

  protected readonly directory = computed(() => {
    const selected = this.selected();
    return selected && this.settings.hasValue()
      ? connectionDirectory(this.settings.value().backupDirectory, selected.name)
      : null;
  });

  protected restorable(artifact: Artifact): boolean {
    return (
      artifact.file !== null && (artifact.status === 'verified' || artifact.status === 'completed')
    );
  }

  protected select(event: Event): void {
    const connection = (event.target as HTMLSelectElement).value;
    void this.router.navigate(['/backups'], { queryParams: { connection } });
  }
}
