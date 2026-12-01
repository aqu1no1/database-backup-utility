import { TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';
import { provideBackend } from '../../core/backend/backend.providers';
import { MockBackend } from '../../core/backend/mock-backend';
import { provideI18nTesting } from '../../core/i18n/i18n.testing';
import { ConnectionTestPage } from './connection-test-page';

describe('ConnectionTestPage', () => {
  async function render(name: string, prepare: (backend: MockBackend) => void = () => undefined) {
    localStorage.clear();
    TestBed.configureTestingModule({
      providers: [provideI18nTesting(), provideBackend(), provideRouter([])],
    });
    const backend = TestBed.inject(MockBackend);
    backend.latencyMs = 0;
    prepare(backend);
    const fixture = TestBed.createComponent(ConnectionTestPage);
    fixture.componentRef.setInput('name', name);
    await fixture.whenStable();
    return { fixture, backend, element: fixture.nativeElement as HTMLElement };
  }

  it('lists the checks and what the engine supports', async () => {
    const { element } = await render('development');

    expect(element.querySelector('h1')?.textContent).toBe('Conexão validada');
    expect(element.textContent).toContain('Servidor PostgreSQL');
    expect(element.textContent).toContain('pg_dump / pg_restore · executor nativo');
    expect(element.textContent).toContain('SELECT 1');
    expect(element.textContent).toContain('O que dá para fazer com PostgreSQL');
    expect(element.textContent).toContain('Restore sobrescrevendo o destino');
  });

  it('confirms the server type on MySQL', async () => {
    const { element } = await render('loja');

    expect(element.textContent).toContain('Servidor MySQL · tipo confirmado');
    expect(element.textContent).toContain('mysqldump / mysql');
  });

  it('shows the error by code and tests again', async () => {
    const { fixture, backend, element } = await render('development', (mock) =>
      mock.failWith('testConnection', 'unreachable'),
    );

    expect(element.querySelector('h1')?.textContent).toBe('Erro de conexão');
    expect(element.querySelector('[role="alert"]')?.textContent).toContain(
      'Não houve resposta de localhost:5432',
    );

    backend.recover('testConnection');
    const retry = [...element.querySelectorAll('button')].find(
      (button) => button.textContent?.trim() === 'Testar de novo',
    ) as HTMLButtonElement;
    retry.click();
    await fixture.whenStable();

    expect(element.querySelector('h1')?.textContent).toBe('Conexão validada');
  });
});
