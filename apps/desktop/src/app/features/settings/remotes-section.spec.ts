import { TestBed } from '@angular/core/testing';
import { NewRemote } from '../../core/backend/backend.models';
import { provideBackend } from '../../core/backend/backend.providers';
import { MockBackend } from '../../core/backend/mock-backend';
import { provideI18nTesting } from '../../core/i18n/i18n.testing';
import { RemotesSection } from './remotes-section';

const SECRET = 'chave-que-nao-aparece';

describe('RemotesSection', () => {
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
    TestBed.configureTestingModule({ providers: [provideI18nTesting(), provideBackend()] });
    const backend = TestBed.inject(MockBackend);
    backend.latencyMs = 0;
    prepare(backend);
    const sent: NewRemote[] = [];
    const add = backend.addRemote.bind(backend);
    backend.addRemote = (remote) => {
      sent.push(remote);
      return add(remote);
    };
    const fixture = TestBed.createComponent(RemotesSection);
    await fixture.whenStable();
    const element = fixture.nativeElement as HTMLElement;

    function input(label: string): HTMLInputElement {
      const found = [...element.querySelectorAll('label')].find(
        (candidate) => candidate.textContent?.trim() === label,
      );
      const control = found ? element.querySelector<HTMLInputElement>(`#${found.htmlFor}`) : null;
      if (!control) {
        throw new Error(`campo ${label} não encontrado`);
      }
      return control;
    }

    async function type(label: string, value: string, event = 'input') {
      const control = input(label);
      control.value = value;
      control.dispatchEvent(new Event(event));
      await fixture.whenStable();
    }

    async function press(label: string) {
      const button = [...element.querySelectorAll('button')].find(
        (candidate) =>
          candidate.textContent?.trim() === label ||
          candidate.getAttribute('aria-label') === label,
      );
      if (!button) {
        throw new Error(`botão ${label} não encontrado`);
      }
      button.click();
      await fixture.whenStable();
    }

    async function fill(name: string) {
      await press('Adicionar');
      await type('Nome', name);
      await type('Bucket', 'backups');
      await type('Região', 'auto');
      await type('Access key ID', 'AKIAEXEMPLO');
      await type('Chave secreta', SECRET);
    }

    return { backend, element, sent, press, fill };
  }

  it('tests and saves a storage without keeping the secret on the page', async () => {
    const { element, sent, press, fill } = await render();

    await fill('r2');
    await press('Testar e salvar');

    expect(sent).toEqual([
      {
        name: 'r2',
        bucket: 'backups',
        region: 'auto',
        prefix: 'database-backup-utility',
        endpoint: null,
        accessKeyId: 'AKIAEXEMPLO',
        secretAccessKey: SECRET,
        test: true,
      },
    ]);
    expect(element.querySelectorAll('li')).toHaveLength(2);
    expect(element.querySelector('form')).toBeNull();
    expect(element.innerHTML).not.toContain(SECRET);
  });

  it('points to the missing fields and to a repeated name', async () => {
    const { element, sent, press, fill } = await render();

    await press('Adicionar');
    await press('Testar e salvar');
    expect(sent).toEqual([]);
    expect(element.textContent).toContain('Campo obrigatório.');
    await press('Cancelar');

    await fill('nuvem');
    await press('Testar e salvar');
    expect(element.textContent).toContain('Já existe um armazenamento com esse nome.');
  });

  it('tests a saved storage and shows the failure by code', async () => {
    const { backend, element, press } = await render();

    await press('Testar o armazenamento nuvem');
    expect(element.querySelector('[role="status"]')?.textContent).toContain('Acesso OK');

    backend.failWith('testRemote', 'auth_failed');
    await press('Testar o armazenamento nuvem');
    expect(element.querySelector('[role="alert"]')?.textContent).toContain('auth_failed');
  });

  it('removes after the confirmation, unless a schedule uses it', async () => {
    const { backend, element, press } = await render((mock) => {
      mock.schedules = [{ ...mock.schedules[0], remote: 'nuvem' }];
    });

    await press('Remover o armazenamento nuvem');
    expect(backend.remotes).toHaveLength(1);
    await press('Remover armazenamento');
    expect(element.querySelector('[role="alert"]')?.textContent).toContain('agendamento');

    backend.schedules = [];
    await press('Remover o armazenamento nuvem');
    await press('Remover armazenamento');
    expect(backend.remotes).toEqual([]);
    expect(element.textContent).toContain('Nenhum armazenamento');
  });
});
