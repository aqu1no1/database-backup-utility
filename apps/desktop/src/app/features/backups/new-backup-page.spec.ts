import { TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';
import { provideBackend } from '../../core/backend/backend.providers';
import { MockBackend } from '../../core/backend/mock-backend';
import { MOCK_PUBLIC_KEY } from '../../core/backend/mock-data';
import { provideI18nTesting } from '../../core/i18n/i18n.testing';
import { NewBackupPage } from './new-backup-page';

describe('NewBackupPage', () => {
  async function render(
    connection: string,
    prepare: (backend: MockBackend) => void = () => undefined,
  ) {
    localStorage.clear();
    TestBed.configureTestingModule({
      providers: [provideI18nTesting(), provideBackend(), provideRouter([])],
    });
    const backend = TestBed.inject(MockBackend);
    backend.latencyMs = 0;
    prepare(backend);
    const fixture = TestBed.createComponent(NewBackupPage);
    fixture.componentRef.setInput('connection', connection);
    await fixture.whenStable();
    const element = fixture.nativeElement as HTMLElement;

    function button(label: string): HTMLButtonElement {
      const found = [...element.querySelectorAll('button')].find(
        (candidate) => candidate.textContent?.trim() === label,
      );
      if (!found) {
        throw new Error(`botão ${label} não encontrado`);
      }
      return found;
    }

    function checkbox(label: string): HTMLInputElement {
      const found = [...element.querySelectorAll('label')]
        .find((candidate) => candidate.textContent?.trim() === label)
        ?.querySelector('input');
      if (!found) {
        throw new Error(`opção ${label} não encontrada`);
      }
      return found;
    }

    async function press(label: string) {
      button(label).click();
      await fixture.whenStable();
    }

    async function check(label: string) {
      checkbox(label).click();
      await fixture.whenStable();
    }

    return { fixture, backend, element, button, checkbox, press, check };
  }

  it('disables compression on PostgreSQL and explains why', async () => {
    const { element, checkbox, press, backend } = await render('development');

    expect(checkbox('Comprimir (zstd)').disabled).toBe(true);
    expect(element.textContent).toContain('o formato custom do pg_dump já é comprimido');
    await press('Iniciar backup');
    expect(backend.backups[0]?.compress).toBe(false);
  });

  it('only starts an encrypted backup with a recipient', async () => {
    const { fixture, element, button, check, press, backend } = await render('loja');

    await check('Comprimir (zstd)');
    await check('Criptografar com age');
    expect(button('Iniciar backup').disabled).toBe(true);

    const input = element.querySelector<HTMLInputElement>('[aria-label="Nova chave pública"]');
    if (!input) {
      throw new Error('campo da chave não encontrado');
    }
    input.value = MOCK_PUBLIC_KEY;
    await press('Adicionar');
    await fixture.whenStable();
    await press('Iniciar backup');

    expect(backend.backups).toEqual([
      {
        connection: 'loja',
        compress: true,
        recipients: [MOCK_PUBLIC_KEY],
        recipientsFile: null,
      },
    ]);
    expect(element.textContent).toContain('Ver backup verificado');
  });

  it('shows the stage and the written bytes, then cancels without publishing', async () => {
    const { element, press, backend } = await render(
      'development',
      (mock) => (mock.pauseBackups = true),
    );
    const before = backend.artifacts['development']?.length;

    await press('Iniciar backup');
    expect(element.querySelector('[aria-current="step"]')?.textContent).toContain('Dump');
    expect(element.textContent).toContain('1 MB gravados');

    await press('Cancelar com segurança');
    expect(element.textContent).toContain('nenhum backup foi criado');
    expect(backend.artifacts['development']).toHaveLength(before ?? 0);
  });

  it('waits in the queue, says so and can be cancelled before starting', async () => {
    const { element, press, backend } = await render(
      'development',
      (mock) => (mock.queueBackups = true),
    );
    const before = backend.artifacts['development']?.length;

    await press('Iniciar backup');
    expect(element.querySelector('[role="status"]')?.textContent).toContain('Na fila');
    expect(element.querySelector('[aria-current="step"]')).toBeNull();

    await press('Cancelar com segurança');
    expect(element.textContent).toContain('nenhum backup foi criado');
    expect(backend.artifacts['development']).toHaveLength(before ?? 0);
  });

  it('shows the failure by code with the stage and keeps the options for a retry', async () => {
    const { element, checkbox, check, press } = await render('loja', (backend) =>
      backend.failWith('startBackup', 'backup_failed'),
    );

    await check('Comprimir (zstd)');
    await press('Iniciar backup');
    expect(element.querySelector('[role="alert"]')?.textContent).toContain('backup_failed');
    expect(element.textContent).toContain('etapa: Dump');

    await press('Tentar de novo');
    expect(checkbox('Comprimir (zstd)').checked).toBe(true);
  });

  it('reports a connection that does not exist', async () => {
    const { element } = await render('inexistente');

    expect(element.textContent).toContain('Conexão não encontrada.');
  });
});
