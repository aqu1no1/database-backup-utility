import { TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';
import { provideBackend } from '../../core/backend/backend.providers';
import { MockBackend } from '../../core/backend/mock-backend';
import { provideI18nTesting } from '../../core/i18n/i18n.testing';
import { BackupDetailPage } from './backup-detail-page';

describe('BackupDetailPage', () => {
  async function render(
    connection: string,
    id: string,
    prepare: (backend: MockBackend) => void = () => undefined,
  ) {
    localStorage.clear();
    TestBed.configureTestingModule({
      providers: [provideI18nTesting(), provideBackend(), provideRouter([])],
    });
    const backend = TestBed.inject(MockBackend);
    backend.latencyMs = 0;
    prepare(backend);
    const fixture = TestBed.createComponent(BackupDetailPage);
    fixture.componentRef.setInput('connection', connection);
    fixture.componentRef.setInput('id', id);
    await fixture.whenStable();
    const element = fixture.nativeElement as HTMLElement;

    function button(label: string): HTMLButtonElement {
      const found = [...element.querySelectorAll('button')].find((candidate) =>
        candidate.textContent?.trim().startsWith(label),
      );
      if (!found) {
        throw new Error(`botão ${label} não encontrado`);
      }
      return found;
    }

    async function press(label: string) {
      button(label).click();
      await fixture.whenStable();
    }

    return { backend, element, button, press };
  }

  it('verifies a backup and shows the checksum and the manifest', async () => {
    const { element, press } = await render('loja', 'bkp_01JC7P1F6R');

    await press('Verificar');

    expect(element.textContent).toContain('conferido');
    expect(element.textContent).toContain('v3');
    expect(element.textContent).toContain('a'.repeat(64));
  });

  it('asks for the private key file before verifying an encrypted backup', async () => {
    const { element, button, press } = await render('development', 'bkp_01JC7Q3M8Z');

    expect(button('Verificar').disabled).toBe(true);
    await press('Escolher…');
    await press('Verificar');

    expect(element.textContent).toContain('conferido');
  });

  it('shows a wrong key by code and stops offering the restore', async () => {
    const { element, press } = await render('development', 'bkp_01JC7Q3M8Z', (backend) =>
      backend.failWith('verifyBackup', 'age_key_mismatch'),
    );

    await press('Escolher…');
    await press('Verificar');

    expect(element.querySelector('[role="alert"]')?.textContent).toContain('age_key_mismatch');
    expect(element.textContent).not.toContain('Restaurar…');
  });

  it('does not verify or restore a failed backup', async () => {
    const { element } = await render('development', 'bkp_01JC6N2K4D');

    expect(element.textContent).toContain('Este backup não pode ser restaurado.');
    expect(element.textContent).not.toContain('Verificar');
    expect(element.textContent).not.toContain('Restaurar…');
  });

  it('sends the backup to S3 and explains when it is already there', async () => {
    const { backend, element, press } = await render('loja', 'bkp_01JC7P1F6R');

    await press('Enviar');
    expect(backend.uploads).toEqual([{ remote: 'nuvem', backup: 'bkp_01JC7P1F6R' }]);
    expect(element.textContent).toContain('Enviado e conferido em nuvem');

    await press('Enviar');
    expect(element.querySelector('[role="alert"]')?.textContent).toContain('já está');
  });

  it('cancels an upload in progress without sending anything', async () => {
    const { backend, element, button, press } = await render(
      'loja',
      'bkp_01JC7P1F6R',
      (backend) => (backend.pauseTransfers = true),
    );

    await press('Enviar');
    await press('Cancelar envio');

    expect(backend.uploads).toEqual([]);
    expect(element.textContent).toContain('Envio cancelado');
    expect(button('Enviar').disabled).toBe(false);
  });

  it('hides the upload when there is no S3 storage', async () => {
    const { element } = await render(
      'loja',
      'bkp_01JC7P1F6R',
      (backend) => (backend.remotes = []),
    );

    expect(element.textContent).not.toContain('Enviar para o S3');
  });
});
