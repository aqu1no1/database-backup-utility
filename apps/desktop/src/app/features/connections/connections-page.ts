import { Component, DestroyRef, computed, inject, signal } from '@angular/core';
import { rxResource, takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { RouterLink } from '@angular/router';
import { TranslocoDirective } from '@jsverse/transloco';
import { BACKEND } from '../../core/backend/backend';
import { ENGINE_LABELS } from '../../core/backend/backend.models';
import { ErrorAlert } from '../../shared/ui/alert/error-alert';
import { StatusBadge } from '../../shared/ui/badge/status-badge';
import { Tag } from '../../shared/ui/badge/tag';
import { Button } from '../../shared/ui/button/button';
import { Note } from '../../shared/ui/card/note';
import { Dialog } from '../../shared/ui/dialog/dialog';
import { PageHeader } from '../../shared/ui/page-header/page-header';

/**
 * Conexões (C1): conexões salvas com o SGBD, o endereço ou arquivo, o usuário e se já passaram
 * por um teste. Leva ao teste (C3), aos backups da conexão e remove com confirmação.
 */
@Component({
  selector: 'app-connections-page',
  imports: [
    Button,
    Dialog,
    ErrorAlert,
    Note,
    PageHeader,
    RouterLink,
    StatusBadge,
    Tag,
    TranslocoDirective,
  ],
  host: { class: 'flex flex-col gap-7' },
  templateUrl: './connections-page.html',
})
export class ConnectionsPage {
  private readonly backend = inject(BACKEND);
  private readonly destroyRef = inject(DestroyRef);

  protected readonly engines = ENGINE_LABELS;
  protected readonly connections = rxResource({ stream: () => this.backend.listConnections() });
  protected readonly removing = signal<string | null>(null);
  protected readonly confirmOpen = signal(false);
  protected readonly removeError = signal<unknown>(null);

  protected readonly hasSqlite = computed(
    () =>
      this.connections.hasValue() &&
      this.connections.value().some((connection) => connection.engine === 'sqlite'),
  );

  protected askRemove(name: string): void {
    this.removeError.set(null);
    this.removing.set(name);
    this.confirmOpen.set(true);
  }

  protected confirmRemove(): void {
    const name = this.removing();
    if (!name) {
      return;
    }
    this.backend
      .removeConnection(name)
      .pipe(takeUntilDestroyed(this.destroyRef))
      .subscribe({
        next: () => {
          this.confirmOpen.set(false);
          this.connections.reload();
        },
        error: (error: unknown) => {
          this.confirmOpen.set(false);
          this.removeError.set(error);
        },
      });
  }
}
