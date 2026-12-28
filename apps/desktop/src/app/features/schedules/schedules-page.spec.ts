import { TestBed } from '@angular/core/testing';
import { provideBackend } from '../../core/backend/backend.providers';
import { MockBackend } from '../../core/backend/mock-backend';
import { provideI18nTesting } from '../../core/i18n/i18n.testing';
import { SchedulesPage } from './schedules-page';

describe('SchedulesPage', () => {
  async function render(prepare: (backend: MockBackend) => void = () => undefined) {
    localStorage.clear();
    TestBed.configureTestingModule({ providers: [provideI18nTesting(), provideBackend()] });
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

  it('shows the commands when there is no schedule', async () => {
    const { element } = await render((backend) => (backend.schedules = []));

    expect(element.textContent).toContain('Nenhum agendamento.');
    expect(element.textContent).toContain('dbu schedule install');
  });
});
