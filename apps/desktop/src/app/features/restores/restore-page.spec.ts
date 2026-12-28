import { TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';
import { of } from 'rxjs';
import { provideBackend } from '../../core/backend/backend.providers';
import { MockBackend } from '../../core/backend/mock-backend';
import { MOCK_SQLITE_FILE } from '../../core/backend/mock-data';
import { provideI18nTesting } from '../../core/i18n/i18n.testing';
import { RestorePage } from './restore-page';

const ENCRYPTED = 'bkp_01JC7Q3M8Z';
const PLAIN = 'bkp_01JC5H9W1T';

describe('RestorePage', () => {
  async function render(
    connection: string,
    backup: string | undefined,
    prepare: (backend: MockBackend) => void = () => undefined,
  ) {
    localStorage.clear();
    TestBed.configureTestingModule({
      providers: [provideI18nTesting(), provideBackend(), provideRouter([])],
    });
    const backend = TestBed.inject(MockBackend);
    backend.latencyMs = 0;
    prepare(backend);
    const fixture = TestBed.createComponent(RestorePage);
    fixture.componentRef.setInput('connection', connection);
    fixture.componentRef.setInput('backup', backup);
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

    function radio(label: string): HTMLInputElement {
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

    async function choose(label: string) {
      radio(label).click();
      await fixture.whenStable();
    }

    async function type(value: string) {
      const input = element.querySelector<HTMLInputElement>('input[type="text"]');
      if (!input) {
        throw new Error('campo de texto não encontrado');
      }
      input.value = value;
      input.dispatchEvent(new Event('input'));
      await fixture.whenStable();
    }

    return { element, backend, button, radio, press, choose, type };
  }

  it('lists only verified backups and restores to a separate database without confirmation', async () => {
    const { element, backend, press } = await render('development', PLAIN);
    expect(element.textContent).not.toContain('bkp_01JC6N2K4D');

    await press('Continuar');
    await press('Restaurar no banco separado');

    expect(backend.restores).toEqual([
      {
        connection: 'development',
        backup: PLAIN,
        identity: null,
        destination: { kind: 'separate', target: 'my_database_restore' },
      },
    ]);
    expect(element.textContent).toContain('Restauração concluída');
    expect(element.textContent).toContain('localhost:5432/my_database_restore');
    expect(element.textContent).toMatch(/pg_restore\s+· 16\.4/);
  });

  it('only overwrites after the exact database name is typed', async () => {
    const { element, backend, button, press, choose, type } = await render('development', PLAIN);
    await press('Continuar');
    await choose('Sobrescrever a origem');
    await press('Continuar para confirmação');

    for (const wrong of ['MY_DATABASE', 'my_database ']) {
      await type(wrong);
      expect(button('Sobrescrever e restaurar').disabled).toBe(true);
    }
    expect(backend.restores).toEqual([]);

    await type('my_database');
    await press('Sobrescrever e restaurar');

    expect(backend.restores[0]?.destination).toEqual({
      kind: 'overwrite',
      confirmation: 'my_database',
    });
    expect(element.textContent).toContain('my_database__previous_20261020T181000Z');
  });

  it('says that MySQL is recreated from the backup and shows where the current one was saved', async () => {
    const { element, backend, press, choose, type } = await render('loja', undefined);
    await press('Continuar');
    await choose('Sobrescrever a origem');
    await press('Continuar para confirmação');
    expect(element.textContent).toContain('O banco será apagado e recriado');

    await type('loja');
    await press('Sobrescrever e restaurar');

    expect(backend.restores[0]?.destination).toEqual({ kind: 'overwrite', confirmation: 'loja' });
    expect(element.textContent).toContain('/backups/loja/loja-20261020T181000Z');
  });

  it('blocks overwriting when the engine does not support it', async () => {
    const { radio, press } = await render('loja', undefined, (mock) => {
      mock.listCapabilities = () => of([{ engine: 'mysql', capabilities: [] }]);
    });
    await press('Continuar');

    expect(radio('Sobrescrever a origem').disabled).toBe(true);
  });

  it('checks the private key as soon as it is chosen and blocks a wrong one', async () => {
    const { element, backend, button, press } = await render('development', ENCRYPTED, (mock) =>
      mock.failWith('checkRestore', 'age_key_mismatch'),
    );
    expect(button('Continuar').disabled).toBe(true);

    await press('Escolher…');
    expect(element.querySelector('[role="alert"]')?.textContent).toContain('age_key_mismatch');
    await press('Continuar');
    expect(element.textContent).toContain('Escolha o backup');

    backend.recover('checkRestore');
    await press('Trocar…');
    await press('Continuar');
    await press('Restaurar no banco separado');
    expect(backend.restores[0]?.identity).toBe(MOCK_SQLITE_FILE);
  });

  it('does not silently replace a requested backup that cannot be restored', async () => {
    const { element, button } = await render('development', 'bkp_01JC6N2K4D');

    expect(element.textContent).toContain('O backup bkp_01JC6N2K4D não pode ser restaurado');
    expect(button('Continuar').disabled).toBe(true);
  });

  it('returns to the destination when it already exists', async () => {
    const { element, press, type } = await render('development', PLAIN);
    await press('Continuar');
    await type('my_database');
    await press('Restaurar no banco separado');

    expect(element.textContent).toContain('já existe e não será sobrescrito');
    expect(element.querySelector('[aria-invalid="true"]')).not.toBeNull();
  });

  it('cancels a running restore', async () => {
    const { element, press } = await render(
      'development',
      PLAIN,
      (mock) => (mock.pauseRestores = true),
    );
    await press('Continuar');
    await press('Restaurar no banco separado');
    expect(element.textContent).toContain('Restaurando');

    await press('Cancelar com segurança');

    expect(element.textContent).toContain('Restauração cancelada');
    expect(element.textContent).toContain('O destino não foi alterado.');
  });

  it('shows a failure by code and goes back to the destination on retry', async () => {
    const { element, press } = await render('development', PLAIN, (mock) =>
      mock.failWith('startRestore', 'restore_failed'),
    );
    await press('Continuar');
    await press('Restaurar no banco separado');

    expect(element.querySelector('[role="alert"]')?.textContent).toContain('restore_failed');
    expect(element.textContent).toContain('O destino não foi alterado.');
    await press('Tentar de novo');
    expect(element.textContent).toContain('Para onde restaurar?');
  });
});
