import { BrowserRouter, Route, Routes } from 'react-router';
import type { AdminApi } from './api/adminApi';
import { ApiProvider } from './app/ApiProvider';
import { routerBasename } from './app/config';
import { NotFoundPage, RedirectIfSignedIn, RequireSession } from './app/Guards';
import { SessionProvider } from './app/SessionProvider';
import { ThemeProvider } from './app/ThemeProvider';
import { ToastProvider } from './components/Toast';
import { AccountsPage } from './pages/AccountsPage';
import { AuditPage } from './pages/AuditPage';
import { DevicesPage } from './pages/DevicesPage';
import { GroupsPage } from './pages/GroupsPage';
import { LoginPage } from './pages/LoginPage';
import { MethodsPage } from './pages/MethodsPage';
import { OverviewPage } from './pages/OverviewPage';
import { PoliciesPage } from './pages/PoliciesPage';
import { SipServerFormPage } from './pages/SipServerFormPage';
import { SipServersPage } from './pages/SipServersPage';
import { UserPage } from './pages/UserPage';
import { UsersPage } from './pages/UsersPage';

export function AppRoutes() {
  return (
    <Routes>
      <Route element={<RedirectIfSignedIn />}>
        <Route path="/login" element={<LoginPage />} />
      </Route>
      <Route element={<RequireSession />}>
        <Route index element={<OverviewPage />} />
        <Route path="users" element={<UsersPage />} />
        <Route path="users/:id" element={<UserPage />} />
        <Route path="groups" element={<GroupsPage />} />
        <Route path="groups/:id" element={<GroupsPage />} />
        <Route path="sip-servers" element={<SipServersPage />} />
        <Route path="sip-servers/new" element={<SipServerFormPage />} />
        <Route path="sip-servers/:id" element={<SipServerFormPage />} />
        <Route path="accounts" element={<AccountsPage />} />
        <Route path="accounts/:id" element={<AccountsPage />} />
        <Route path="methods" element={<MethodsPage />} />
        <Route path="policies" element={<PoliciesPage />} />
        <Route path="devices" element={<DevicesPage />} />
        <Route path="audit" element={<AuditPage />} />
        <Route path="*" element={<NotFoundPage />} />
      </Route>
    </Routes>
  );
}

export interface AppProps {
  api: AdminApi;
}

export function App({ api }: AppProps) {
  return (
    <ApiProvider api={api}>
      <ThemeProvider>
        <ToastProvider>
          <SessionProvider>
            <BrowserRouter basename={routerBasename}>
              <AppRoutes />
            </BrowserRouter>
          </SessionProvider>
        </ToastProvider>
      </ThemeProvider>
    </ApiProvider>
  );
}
