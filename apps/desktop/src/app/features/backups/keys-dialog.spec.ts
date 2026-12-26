import { TestBed } from '@angular/core/testing';
import { AppError } from '../../core/backend/backend.models';
import { provideBackend } from '../../core/backend/backend.providers';
import { MockBackend } from '../../core/backend/mock-backend';
import { MOCK_KEY_FILE, MOCK_PUBLIC_KEY, MOCK_SQLITE_FILE } from '../../core/backend/mock-data';
import { provideI18nTesting } from '../../core/i18n/i18n.testing';
import { throwError } from 'rxjs';
import { KeysDialog } from './keys-dialog';

describe('KeysDialog', () => {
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
    const fixture = TestBed.createComponent(KeysDialog);
    const used: string[] = [];
    fixture.componentInstance.useKey.subscribe((key) => used.push(key));
    fixture.componentRef.setInput('open', true);
    await fixture.whenStable();
    const element = fixture.nativeElement as HTMLElement;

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

    return { fixture, element, used, press };
  }

  it('generates a pair and hands only the public key to the backup', async () => {
    const { fixture, element, used, press } = await render();

    await press('Escolher…');
    expect(element.textContent).toContain(MOCK_KEY_FILE);
    await press('Gerar par de chaves');
    expect(element.textContent).toContain(MOCK_PUBLIC_KEY);
    await press('Usar esta chave no backup');

    expect(used).toEqual([MOCK_PUBLIC_KEY]);
    expect(fixture.componentInstance.open()).toBe(false);
    expect(element.textContent).not.toContain(MOCK_PUBLIC_KEY);
  });

  it('shows the public key of an existing file', async () => {
    const { element, press } = await render((backend) => {
      backend.chooseFile = () => backend.chooseSaveFile();
    });

    await press('Consultar chave');
    await press('Escolher…');

    expect(element.textContent).toContain('Chave pública correspondente');
    expect(element.textContent).toContain(MOCK_PUBLIC_KEY);
    expect(element.textContent).not.toContain(MOCK_SQLITE_FILE);
  });

  it('explains that the chosen file already exists', async () => {
    const { element, press } = await render((backend) => {
      backend.generateKey = () =>
        throwError(() => new AppError('invalid_input', { field: 'path', reason: 'exists' }));
    });

    await press('Escolher…');
    await press('Gerar par de chaves');

    expect(element.querySelector('[role="alert"]')?.textContent).toContain(
      'Já existe um arquivo nesse caminho',
    );
  });
});
