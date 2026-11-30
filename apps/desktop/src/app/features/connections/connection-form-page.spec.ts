import { TestBed } from '@angular/core/testing';
import { Router, provideRouter } from '@angular/router';
import { ErrorCode, NewConnection } from '../../core/backend/backend.models';
import { provideBackend } from '../../core/backend/backend.providers';
import { MockBackend } from '../../core/backend/mock-backend';
import { provideI18nTesting } from '../../core/i18n/i18n.testing';
import { ConnectionFormPage } from './connection-form-page';

const SECRET = 'senha-que-nao-aparece';

describe('ConnectionFormPage', () => {
  async function render(prepare: (backend: MockBackend) => void = () => undefined) {
    localStorage.clear();
    TestBed.configureTestingModule({
      providers: [provideI18nTesting(), provideBackend(), provideRouter([])],
    });
    const backend = TestBed.inject(MockBackend);
    backend.latencyMs = 0;
    prepare(backend);
    const sent: NewConnection[] = [];
    const add = backend.addConnection.bind(backend);
    backend.addConnection = (connection) => {
      sent.push(connection);
      return add(connection);
    };
    const navigate = vi.spyOn(TestBed.inject(Router), 'navigate').mockResolvedValue(true);
    const fixture = TestBed.createComponent(ConnectionFormPage);
    await fixture.whenStable();
    const element = fixture.nativeElement as HTMLElement;

    async function type(label: string, value: string) {
      const input = field(label);
      input.value = value;
      input.dispatchEvent(new Event('input'));
      await fixture.whenStable();
    }

    function field(label: string): HTMLInputElement {
      const found = [...element.querySelectorAll('label')].find(
        (candidate) => candidate.textContent?.trim() === label,
      );
      const input = found ? element.querySelector<HTMLInputElement>(`#${found.htmlFor}`) : null;
      if (!input) {
        throw new Error(`campo ${label} não encontrado`);
      }
      return input;
    }

    async function press(label: string) {
      const button = [...element.querySelectorAll('button')].find(
        (candidate) => candidate.textContent?.trim() === label,
      );
      if (!button) {
        throw new Error(`botão ${label} não encontrado`);
      }
      button.click();
      await fixture.whenStable();
    }

    async function fillServer() {
      await type('Nome', 'prod');
      await type('Banco', 'app');
      await type('Usuário', 'backup');
      await type('Senha', SECRET);
    }

    return { fixture, element, sent, navigate, type, field, press, fillServer };
  }

  it('saves a PostgreSQL connection without testing and keeps the password off the page', async () => {
    const { element, sent, navigate, press, fillServer } = await render();

    await fillServer();
    await press('Salvar sem testar');

    expect(sent).toEqual([
      {
        name: 'prod',
        engine: 'postgresql',
        host: 'localhost',
        port: 5432,
        database: 'app',
        user: 'backup',
        tls: 'auto',
        authDatabase: null,
        password: SECRET,
        test: false,
      },
    ]);
    expect(navigate).toHaveBeenCalledWith(['/connections']);
    expect(element.textContent).not.toContain(SECRET);
  });

  it('opens the test result after testing and saving', async () => {
    const { sent, navigate, press, fillServer } = await render();

    await fillServer();
    await press('Testar e salvar');

    expect(sent[0]?.test).toBe(true);
    expect(navigate).toHaveBeenCalledWith(['/connections', 'prod', 'test']);
  });

  it('changes the default port and asks for the authentication database on MongoDB', async () => {
    const { field, press, sent, fillServer } = await render();

    await press('MongoDB');
    expect(field('Porta').value).toBe('27017');
    expect(field('Banco de autenticação').value).toBe('admin');

    await fillServer();
    await press('Salvar sem testar');
    expect(sent[0]).toMatchObject({ engine: 'mongodb', port: 27017, authDatabase: 'admin' });
  });

  it('warns that MySQL and MariaDB do not mix', async () => {
    const { element, press } = await render();

    await press('MariaDB');

    expect(element.textContent).toContain('MySQL e MariaDB não se misturam');
  });

  it('saves SQLite with just the name and the chosen file', async () => {
    const { element, sent, press, type } = await render();

    await press('SQLite');
    expect(element.textContent).not.toContain('Senha');
    await type('Nome', 'local');
    await press('Salvar');
    expect(element.textContent).toContain('Escolha o arquivo do banco.');
    expect(sent).toEqual([]);

    await press('Escolher arquivo…');
    await press('Salvar');
    expect(sent).toEqual([
      { name: 'local', engine: 'sqlite', path: './data/escolhido.sqlite3', test: false },
    ]);
  });

  it('points out the missing fields before calling the backend', async () => {
    const { element, sent, type, press } = await render();

    await type('Nome', '-ruim');
    await type('Porta', '70000');
    await press('Testar e salvar');

    expect(sent).toEqual([]);
    expect(element.textContent).toContain('Comece com letra ou número');
    expect(element.textContent).toContain('Use uma porta entre 1 e 65535.');
    expect(element.querySelectorAll('[aria-invalid="true"]').length).toBeGreaterThan(2);
  });

  it('marks the name when a connection with it already exists', async () => {
    const { element, press, type, fillServer } = await render();

    await fillServer();
    await type('Nome', 'development');
    await press('Salvar sem testar');

    expect(element.textContent).toContain('Já existe uma conexão com esse nome.');
  });

  it.each<ErrorCode>([
    'auth_failed',
    'database_not_found',
    'unreachable',
    'tls_failed',
    'tool_unavailable',
    'engine_mismatch',
  ])('shows %s by code when the test fails, without the password', async (code) => {
    const { element, sent, press, fillServer } = await render((backend) =>
      backend.failWith('addConnection', code),
    );

    await fillServer();
    await press('Testar e salvar');

    const alert = element.querySelector('[role="alert"]');
    expect(alert?.textContent).toContain(code);
    expect(element.querySelector('h1')?.textContent).toBe('Erro de conexão');
    expect(element.textContent).not.toContain(SECRET);

    await press('Editar conexão');
    expect(element.querySelector('form')).not.toBeNull();
    await press('Testar e salvar');
    expect(sent).toHaveLength(2);
  });
});
