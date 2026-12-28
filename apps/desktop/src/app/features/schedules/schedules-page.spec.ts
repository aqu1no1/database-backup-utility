import { TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';
import { provideBackend } from '../../core/backend/backend.providers';
import { MockBackend } from '../../core/backend/mock-backend';
import { provideI18nTesting } from '../../core/i18n/i18n.testing';
import { SchedulesPage } from './schedules-page';

describe('SchedulesPage', () => {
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
    const fixture = TestBed.createComponent(SchedulesPage);
    await fixture.whenStable();
    return { fixture, backend, element: fixture.nativeElement as HTMLElement };
  }

  it('shows the last result and pauses a schedule', async () => {
    const { fixture, backend, element } = await render();
    const items = element.querySelectorAll('li');
    expect(items).toHaveLength(2);
    expect(items[0].textContent).toContain('todos os dias às 02:30');
    expect(items[1].textContent).toContain('código unreachable');

    items[0].querySelector('input')?.click();
    await fixture.whenStable();

    expect(backend.schedules[0].enabled).toBe(false);
    expect(element.querySelector('li')?.textContent).toContain('Pausado');
  });

  it('keeps the schedule enabled when pausing fails', async () => {
    const { fixture, element } = await render((backend) =>
      backend.failWith('setScheduleEnabled', 'internal'),
    );

    element.querySelector('input')?.click();
    await fixture.whenStable();

    expect(element.querySelector('[role="alert"]')).not.toBeNull();
    expect(element.querySelector('input')?.checked).toBe(true);
  });

  it('removes a schedule only after the confirmation', async () => {
    const { fixture, backend, element } = await render();

    element
      .querySelector<HTMLButtonElement>('[aria-label="Remover o agendamento noite"]')
      ?.click();
    await fixture.whenStable();
    expect(backend.schedules).toHaveLength(2);

    const confirm = [...element.querySelectorAll<HTMLButtonElement>('dialog button')].find(
      (button) => button.textContent?.trim() === 'Remover',
    );
    confirm?.click();
    await fixture.whenStable();

    expect(backend.schedules.map(({ name }) => name)).toEqual(['semanal']);
    expect(element.querySelectorAll('li')).toHaveLength(1);
  });

  it('shows how to install the timer when there is no schedule', async () => {
    const { element } = await render((backend) => (backend.schedules = []));

    expect(element.textContent).toContain('Nenhum agendamento.');
    expect(element.textContent).toContain('dbu schedule install');
  });
});
