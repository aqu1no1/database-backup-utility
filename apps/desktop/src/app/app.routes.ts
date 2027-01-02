import { Routes } from '@angular/router';

export const routes: Routes = [
  { path: '', pathMatch: 'full', redirectTo: 'dashboard' },
  {
    path: 'dashboard',
    loadComponent: () => import('./features/dashboard/dashboard-page').then((m) => m.DashboardPage),
  },
  {
    path: 'connections',
    loadComponent: () =>
      import('./features/connections/connections-page').then((m) => m.ConnectionsPage),
  },
  {
    path: 'connections/new',
    loadComponent: () =>
      import('./features/connections/connection-form-page').then((m) => m.ConnectionFormPage),
  },
  {
    path: 'connections/:name/test',
    loadComponent: () =>
      import('./features/connections/connection-test-page').then((m) => m.ConnectionTestPage),
  },
  {
    path: 'backups',
    loadComponent: () => import('./features/backups/backups-page').then((m) => m.BackupsPage),
  },
  {
    path: 'backups/new',
    loadComponent: () => import('./features/backups/new-backup-page').then((m) => m.NewBackupPage),
  },
  {
    path: 'backups/remote',
    loadComponent: () =>
      import('./features/backups/remote-backups-page').then((m) => m.RemoteBackupsPage),
  },
  {
    path: 'backups/:id',
    loadComponent: () =>
      import('./features/backups/backup-detail-page').then((m) => m.BackupDetailPage),
  },
  {
    path: 'restores',
    loadComponent: () => import('./features/restores/restore-page').then((m) => m.RestorePage),
  },
  {
    path: 'schedules',
    loadComponent: () => import('./features/schedules/schedules-page').then((m) => m.SchedulesPage),
  },
  {
    path: 'schedules/new',
    loadComponent: () =>
      import('./features/schedules/schedule-form-page').then((m) => m.ScheduleFormPage),
  },
  {
    path: 'history',
    loadComponent: () => import('./features/history/history-page').then((m) => m.HistoryPage),
  },
  {
    path: 'settings',
    loadComponent: () => import('./features/settings/settings-page').then((m) => m.SettingsPage),
  },
  { path: '**', redirectTo: 'dashboard' },
];
