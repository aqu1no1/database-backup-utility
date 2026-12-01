import { Component, computed, inject, input } from '@angular/core';
import { rxResource } from '@angular/core/rxjs-interop';
import { RouterLink } from '@angular/router';
import { TranslocoDirective } from '@jsverse/transloco';
import { BACKEND } from '../../core/backend/backend';
import {
  ConnectionTest,
  ENGINE_LABELS,
  ServerConnection,
} from '../../core/backend/backend.models';
import { ErrorAlert } from '../../shared/ui/alert/error-alert';
import { StatusBadge } from '../../shared/ui/badge/status-badge';
import { Button } from '../../shared/ui/button/button';
import { PageHeader } from '../../shared/ui/page-header/page-header';
import { ConnectionFailure } from './connection-failure';

type Translate = (key: string, params?: Record<string, unknown>) => string;

interface Check {
  readonly label: string;
  readonly value: string;
}

/**
 * Teste de uma conexão salva: verificações e capacidades do SGBD quando passa (C3), ou o erro
 * por `code` com a opção de testar de novo (C4).
 */
@Component({
  selector: 'app-connection-test-page',
  imports: [
    Button,
    ConnectionFailure,
    ErrorAlert,
    PageHeader,
    RouterLink,
    StatusBadge,
    TranslocoDirective,
  ],
  host: { class: 'flex flex-col gap-7' },
  templateUrl: './connection-test-page.html',
})
export class ConnectionTestPage {
  private readonly backend = inject(BACKEND);

  readonly name = input.required<string>();

  protected readonly engines = ENGINE_LABELS;
  protected readonly connections = rxResource({ stream: () => this.backend.listConnections() });
  protected readonly capabilities = rxResource({ stream: () => this.backend.listCapabilities() });
  protected readonly result = rxResource({
    params: () => this.name(),
    stream: ({ params }) => this.backend.testConnection(params),
  });

  protected readonly server = computed<ServerConnection | null>(() => {
    if (!this.connections.hasValue()) {
      return null;
    }
    const found = this.connections.value().find(({ name }) => name === this.name());
    return found && found.engine !== 'sqlite' ? found : null;
  });

  protected readonly engineCapabilities = computed(() => {
    const server = this.server();
    if (!server || !this.capabilities.hasValue()) {
      return [];
    }
    return (
      this.capabilities.value().find(({ engine }) => engine === server.engine)?.capabilities ?? []
    );
  });

  protected checks(t: Translate, report: ConnectionTest, connection: ServerConnection): Check[] {
    const server = t('connections.result.server', { engine: ENGINE_LABELS[connection.engine] });
    const mysqlFamily = connection.engine === 'mysql' || connection.engine === 'mariadb';
    return [
      { label: t('connections.result.auth'), value: t('connections.result.authValue') },
      {
        label: t('connections.result.query'),
        value: connection.engine === 'mongodb' ? 'ping' : 'SELECT 1',
      },
      {
        label: mysqlFamily ? t('connections.result.typeConfirmed', { server }) : server,
        value: report.serverVersion,
      },
      {
        label: t('connections.result.tools', {
          tools: report.tools,
          runner: t('connections.runner.' + report.runner),
        }),
        value: report.toolVersion,
      },
      { label: t('connections.result.tls'), value: t('connections.tls.' + connection.tls) },
    ];
  }
}
