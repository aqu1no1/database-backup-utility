import { TestBed } from '@angular/core/testing';
import { Router, provideRouter } from '@angular/router';
import { NewSchedule } from '../../core/backend/backend.models';
import { provideBackend } from '../../core/backend/backend.providers';
import { MockBackend } from '../../core/backend/mock-backend';
import { provideI18nTesting } from '../../core/i18n/i18n.testing';
import { ScheduleFormPage } from './schedule-form-page';

describe('ScheduleFormPage', () => {
  async function render(prepare: (backend: MockBackend) => void = () => undefined) {
    localStorage.clear();
    TestBed.configureTestingModule({
      providers: [provideI18nTesting(), provideBackend(), provideRouter([])],
    });
    const backend = TestBed.inject(MockBackend);
    backend.latencyMs = 0;
    prepare(backend);
    const sent: NewSchedule[] = [];
    const add = backend.addSchedule.bind(backend);
    backend.addSchedule = (schedule) => {
      sent.push(schedule);
      return add(schedule);
    };
    const navigate = vi.spyOn(TestBed.inject(Router), 'navigate').mockResolvedValue(true);
    const fixture = TestBed.createComponent(ScheduleFormPage);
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

    async function toggle(label: string) {
      const found = [...element.querySelectorAll('label')].find(
        (candidate) => candidate.textContent?.trim() === label,
      );
      found?.querySelector('input')?.click();
      await fixture.whenStable();
    }

    return { element, sent, navigate, type, press, toggle };
  }

  it('creates a schedule with the chosen days and S3 storage', async () => {
    const { sent, navigate, type, press, toggle } = await render();

    await type('Nome', 'madrugada');
    await type('Conexão', 'development', 'change');
    await type('Horário', '03:15');
    await type('Destino', 'nuvem', 'change');
    await toggle('sáb');
    await toggle('dom');
    await press('Criar agendamento');

    expect(sent).toEqual([
      {
        name: 'madrugada',
        connection: 'development',
        time: '03:15',
        days: ['mon', 'tue', 'wed', 'thu', 'fri'],
        compress: false,
        recipientsFile: null,
        remote: 'nuvem',
      },
    ]);
    expect(navigate).toHaveBeenCalledWith(['/schedules']);
  });

  it('points to the missing fields and to a repeated name', async () => {
    const { element, sent, navigate, type, press } = await render();

    await press('Criar agendamento');
    expect(element.textContent).toContain('Campo obrigatório.');
    expect(sent).toEqual([]);

    await type('Nome', 'noite');
    await type('Conexão', 'development', 'change');
    await press('Criar agendamento');
    expect(element.textContent).toContain('Já existe um agendamento com esse nome.');
    expect(navigate).not.toHaveBeenCalled();
  });

  it('asks for a connection first when there is none', async () => {
    const { element } = await render((backend) => (backend.connections = []));

    expect(element.querySelector('form')).toBeNull();
    expect(element.textContent).toContain('Nova conexão');
  });
});
