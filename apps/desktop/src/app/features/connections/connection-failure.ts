import { Component, computed, input } from '@angular/core';
import { TranslocoDirective } from '@jsverse/transloco';
import {
  AppError,
  ENGINE_LABELS,
  ErrorCode,
  ServerEngine,
  TlsMode,
} from '../../core/backend/backend.models';
import { Alert } from '../../shared/ui/alert/alert';
import { ErrorAlert } from '../../shared/ui/alert/error-alert';
import { StatusBadge } from '../../shared/ui/badge/status-badge';

export interface ConnectionTarget {
  readonly engine: ServerEngine;
  readonly host: string;
  readonly port: number;
  readonly database: string;
  readonly user: string;
  readonly tls: TlsMode;
}

const CONNECTION_FAILURES: readonly ErrorCode[] = [
  'auth_failed',
  'database_not_found',
  'unreachable',
  'tls_failed',
  'tool_unavailable',
  'engine_mismatch',
];

/**
 * Erro de conexão (C4): título, texto e dica do `code` estável, montados com o endereço e o
 * usuário da conexão, nunca com a senha. Outros erros viram o alerta genérico. As ações vêm do
 * conteúdo projetado.
 */
@Component({
  selector: 'app-connection-failure',
  imports: [Alert, ErrorAlert, StatusBadge, TranslocoDirective],
  host: { class: 'card flex flex-col gap-5 p-6' },
  template: `
    <ng-container *transloco="let t">
      <app-status-badge class="self-start" tone="danger">{{
        t('connections.failure.heading')
      }}</app-status-badge>
      @if (code(); as code) {
        <app-alert
          tone="danger"
          [title]="t('errors.' + code + '.title')"
          [code]="code"
          [codeLabel]="t('errors.codeLabel')"
        >
          {{ t('connections.failure.text.' + code, params()) }}
          {{ t('errors.' + code + '.hint') }}
        </app-alert>
      } @else {
        <app-error-alert [title]="t('connections.failure.heading')" [error]="error()" />
      }
      <p class="m-0 text-sm text-fg-muted">{{ t('connections.failure.passwordNote') }}</p>
      <div class="flex flex-wrap gap-3"><ng-content /></div>
    </ng-container>
  `,
})
export class ConnectionFailure {
  readonly error = input.required<unknown>();
  readonly connection = input.required<ConnectionTarget>();

  protected readonly code = computed(() => {
    const error = this.error();
    return error instanceof AppError && CONNECTION_FAILURES.includes(error.code)
      ? error.code
      : null;
  });

  protected readonly params = computed(() => {
    const connection = this.connection();
    return {
      user: connection.user,
      database: connection.database,
      address: `${connection.host}:${connection.port}`,
      engine: ENGINE_LABELS[connection.engine],
      tls: connection.tls,
    };
  });
}
