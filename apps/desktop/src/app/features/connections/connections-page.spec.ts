import { TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';
import { provideBackend } from '../../core/backend/backend.providers';
import { MockBackend } from '../../core/backend/mock-backend';
import { provideI18nTesting } from '../../core/i18n/i18n.testing';
import { ConnectionsPage } from './connections-page';

describe('ConnectionsPage', () => {
  beforeAll(() => {
    const prototype = HTMLDialogElement.prototype;
    if (typeof prototype.showModal !== 'function') {
      prototype.showModal = function (this: HTMLDialogElement) {
        this.setAttribute('open', '');
      };
      prototype.close = function (this: HTMLDialogElement) {
        this.removeAttribute('open');
        this.dispatchEvent(new Event('close'));
      };
    }
  });

  async function render(prepare: (backend: MockBackend) => void = () => undefined) {
    localStorage.clear();
    TestBed.configureTestingModule({
      providers: [provideI18nTesting(), provideBackend(), provideRouter([])],
    });
    const backend = TestBed.inject(MockBackend);
    backend.latencyMs = 0;
    prepare(backend);
    const fixture = TestBed.createComponent(ConnectionsPage);
    await fixture.whenStable();
    return { fixture, backend, element: fixture.nativeElement as HTMLElement };
  }

  function card(element: HTMLElement, name: string): HTMLElement {
    const item = [...element.querySelectorAll('li')].find(
      (candidate) => candidate.querySelector('h2')?.textContent === name,
    );
    if (!item) {
      throw new Error(`conexão ${name} não encontrada`);
    }
    return item;
  }

  it('lists each connection with its address, user, TLS and test status', async () => {
    const { element } = await render();

    expect(element.querySelector('.overline')?.textContent).toContain('5');
    const development = card(element, 'development');
    expect(development.textContent).toContain('localhost:5432/my_database');
    expect(development.textContent).toContain('usuário postgres');
    expect(development.textContent).toContain('TLS Automático');
    expect(development.textContent).toContain('Validada');
    expect(card(element, 'blog').textContent).toContain('Não testada');
    expect(card(element, 'eventos').textContent).toContain('auth admin');
  });

  it('shows SQLite as a local file without a connection test', async () => {
    const { element } = await render();
    const sqlite = card(element, 'app-local');

    expect(sqlite.textContent).toContain('./data/app.db');
    expect(sqlite.textContent).toContain('Arquivo local');
    expect(sqlite.textContent).not.toContain('Testar conexão');
    expect(element.textContent).toContain('não têm teste de conexão');
  });

  it('shows the empty state and the read error', async () => {
    const empty = await render((backend) => (backend.connections = []));
    expect(empty.element.textContent).toContain('Nenhuma conexão cadastrada ainda.');
    TestBed.resetTestingModule();

    const failed = await render((backend) => backend.failWith('listConnections', 'internal'));
    expect(failed.element.querySelector('[role="alert"]')?.textContent).toContain('internal');
  });

  it('removes a connection only after the confirmation', async () => {
    const { fixture, backend, element } = await render();

    card(element, 'loja').querySelector<HTMLButtonElement>('[aria-label="Remover a conexão loja"]')?.click();
    await fixture.whenStable();
    expect(element.querySelector('dialog')?.open).toBe(true);
    expect(backend.connections.some(({ name }) => name === 'loja')).toBe(true);

    const confirm = [...element.querySelectorAll('dialog button')].find(
      (button) => button.textContent?.trim() === 'Remover',
    ) as HTMLButtonElement;
    confirm.click();
    await fixture.whenStable();

    expect(backend.connections.some(({ name }) => name === 'loja')).toBe(false);
    expect(element.textContent).not.toContain('localhost:3306/loja');
  });

  it('keeps the connection and explains when the removal fails', async () => {
    const { fixture, element } = await render((backend) =>
      backend.failWith('removeConnection', 'keychain_unavailable'),
    );

    card(element, 'loja').querySelector<HTMLButtonElement>('[aria-label="Remover a conexão loja"]')?.click();
    await fixture.whenStable();
    const confirm = [...element.querySelectorAll('dialog button')].find(
      (button) => button.textContent?.trim() === 'Remover',
    ) as HTMLButtonElement;
    confirm.click();
    await fixture.whenStable();

    expect(element.querySelector('[role="alert"]')?.textContent).toContain('keychain_unavailable');
    expect(card(element, 'loja')).toBeTruthy();
  });
});
