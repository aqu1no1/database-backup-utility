import { TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';
import { provideBackend } from '../../core/backend/backend.providers';
import { MockBackend } from '../../core/backend/mock-backend';
import { provideI18nTesting } from '../../core/i18n/i18n.testing';
import { BackupsPage } from './backups-page';

describe('BackupsPage', () => {
  async function render(
    connection?: string,
    prepare: (backend: MockBackend) => void = () => undefined,
  ) {
    localStorage.clear();
    TestBed.configureTestingModule({
      providers: [provideI18nTesting(), provideBackend(), provideRouter([])],
    });
    const backend = TestBed.inject(MockBackend);
    backend.latencyMs = 0;
    prepare(backend);
    const fixture = TestBed.createComponent(BackupsPage);
    fixture.componentRef.setInput('connection', connection);
    await fixture.whenStable();
    return fixture.nativeElement as HTMLElement;
  }

  function row(element: HTMLElement, id: string): HTMLElement {
    const found = [...element.querySelectorAll<HTMLElement>('tbody tr')].find((candidate) =>
      candidate.textContent?.includes(id),
    );
    if (!found) {
      throw new Error(`backup ${id} não encontrado`);
    }
    return found;
  }

  it('lists only the backups of the chosen connection', async () => {
    const element = await render('loja');

    expect(element.querySelectorAll('tbody tr')).toHaveLength(1);
    expect(row(element, 'bkp_01JC7P1F6R').textContent).toContain('Comprimido');
    expect(element.textContent).toContain('localhost:3306/loja');
  });

  it('offers restore for a published backup and only the error for a failed one', async () => {
    const element = await render('development');

    expect(row(element, 'bkp_01JC7Q3M8Z').textContent).toContain('Restaurar…');
    const failed = row(element, 'bkp_01JC6N2K4D');
    expect(failed.textContent).toContain('Ver erro');
    expect(failed.textContent).toContain('nada foi publicado');
    expect(failed.textContent).not.toContain('Restaurar…');
  });

  it('shows the empty states', async () => {
    expect((await render('eventos')).textContent).toContain('Nenhum backup desta conexão ainda.');
    TestBed.resetTestingModule();

    const element = await render(undefined, (backend) => (backend.connections = []));
    expect(element.textContent).toContain('Cadastre uma conexão para fazer backups.');
  });

  it('shows the read error by code', async () => {
    const element = await render('development', (backend) =>
      backend.failWith('listArtifacts', 'internal'),
    );

    expect(element.querySelector('[role="alert"]')?.textContent).toContain('internal');
  });
});
