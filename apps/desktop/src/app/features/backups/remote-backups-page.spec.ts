import { TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';
import { provideBackend } from '../../core/backend/backend.providers';
import { MockBackend } from '../../core/backend/mock-backend';
import { provideI18nTesting } from '../../core/i18n/i18n.testing';
import { RemoteBackupsPage } from './remote-backups-page';

const NEWEST = 'my_database-20261020T023000Z.dump';
const OLDEST = 'my_database-20261019T023000Z.dump';

describe('RemoteBackupsPage', () => {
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
    const fixture = TestBed.createComponent(RemoteBackupsPage);
    await fixture.whenStable();
    const element = fixture.nativeElement as HTMLElement;

    async function press(label: string, scope: ParentNode = element) {
      const button = [...scope.querySelectorAll<HTMLButtonElement>('button')].find(
        (candidate) =>
          candidate.getAttribute('aria-label') === label || candidate.textContent?.trim() === label,
      );
      if (!button) {
        throw new Error(`botão ${label} não encontrado`);
      }
      button.click();
      await fixture.whenStable();
    }

    async function keepLast(value: string) {
      const input = element.querySelector<HTMLInputElement>('[formControlName="keepLast"]');
      if (!input) {
        throw new Error('campo não encontrado');
      }
      input.value = value;
      input.dispatchEvent(new Event('input'));
      await fixture.whenStable();
    }

    function dialog(index: number): HTMLDialogElement {
      return element.querySelectorAll('dialog')[index];
    }

    return { backend, element, press, keepLast, dialog };
  }

  it('downloads a backup to a connection of the same engine and offers the restore', async () => {
    const { backend, element, press, dialog } = await render();

    await press(`Baixar ${NEWEST}`);
    const options = [...dialog(0).querySelectorAll('option')].map((option) => option.value);
    expect(options).toContain('development');
    expect(options).not.toContain('loja');
    await press('Baixar', dialog(0));

    expect(backend.downloads).toEqual([{ backup: NEWEST, connection: 'development' }]);
    const restore = [...element.querySelectorAll('a')].find((link) =>
      link.textContent?.includes('Restaurar'),
    );
    expect(restore?.getAttribute('href')).toBe('/restores?connection=development&backup=nuvem_1');
  });

  it('cancels a download in progress', async () => {
    const { backend, element, press, dialog } = await render(
      (backend) => (backend.pauseTransfers = true),
    );

    await press(`Baixar ${NEWEST}`);
    await press('Baixar', dialog(0));
    await press('Cancelar download');

    expect(backend.downloads).toEqual([]);
    expect(element.textContent).toContain('Download cancelado');
  });

  it('deletes only after the preview and the confirmation', async () => {
    const { backend, element, press, keepLast, dialog } = await render();

    await keepLast('1');
    await press('Ver o que seria apagado');
    expect(element.querySelector('form ul')?.textContent).toContain(OLDEST);
    expect(element.querySelector('form ul')?.textContent).not.toContain(NEWEST);
    await press('Apagar do bucket…');
    expect(backend.remoteBackups).toHaveLength(2);

    await press('Apagar', dialog(1));
    expect(backend.remoteBackups.map(({ name }) => name)).toEqual([NEWEST]);
    expect(element.textContent).toContain('Backups apagados do bucket: 1');
  });

  it('asks for a new preview when the bucket changed or the rule is invalid', async () => {
    const { backend, element, press, keepLast, dialog } = await render();

    await keepLast('0');
    await press('Ver o que seria apagado');
    expect(element.textContent).toContain('Use números inteiros');

    await keepLast('1');
    await press('Ver o que seria apagado');
    backend.remoteBackups = [...backend.remoteBackups, ...backend.remoteBackups];
    await press('Apagar', dialog(1));
    expect(element.textContent).toContain('A lista do bucket mudou');
    expect(backend.remoteBackups).toHaveLength(4);
  });

  it('points to the settings when there is no storage', async () => {
    const { element } = await render((backend) => (backend.remotes = []));

    expect(element.textContent).toContain('Nenhum armazenamento S3 salvo.');
    expect(element.querySelector('a[href="/settings"]')).not.toBeNull();
  });
});
