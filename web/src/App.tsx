import { Component, lazy, Suspense, type ReactNode } from 'react'
import { Outlet, Route, Routes } from 'react-router-dom'
import { Button } from '@/components/ui/button'
import { ListSkeleton } from '@/components/ui/skeleton'
import { BootSplash, RequireAuth } from '@/components/layout/auth-layout'

import LoginPage from '@/pages/login'
import RegisterPage from '@/pages/register'
import InvitePage from '@/pages/invite'
import SetupPasswordPage from '@/pages/setup-password'
import DeleteCancelPage from '@/pages/delete-cancel'
import AuthorizePage from '@/pages/authorize'
import NativeCallback from '@/pages/native-callback'
import NotFoundPage from '@/pages/not-found'

const loadAppShell = () => import('@/components/layout/app-shell')
const AppShell = lazy(() => loadAppShell().then(({ AppShell }) => ({ default: AppShell })))
const RequireAdmin = lazy(() => loadAppShell().then(({ RequireAdmin }) => ({ default: RequireAdmin })))
const RequireSuper = lazy(() => loadAppShell().then(({ RequireSuper }) => ({ default: RequireSuper })))

const ConsolePage = lazy(() => import('@/pages/console'))
const SessionsPage = lazy(() => import('@/pages/sessions'))
const PasskeysPage = lazy(() => import('@/pages/passkeys'))
const SecurityPage = lazy(() => import('@/pages/security'))
const AccountPage = lazy(() => import('@/pages/account'))
const ConnectionsPage = lazy(() => import('@/pages/connections'))
const ActivityPage = lazy(() => import('@/pages/activity'))
const AdminUsersPage = lazy(() => import('@/pages/admin/users'))
const AdminOverviewPage = lazy(() => import('@/pages/admin/overview'))
const MailPreviewPage = lazy(() => import('@/pages/admin/mail-preview'))
const AdminUserDetailPage = lazy(() => import('@/pages/admin/user-detail'))
const AdminAccessPage = lazy(() => import('@/pages/admin/access'))
const AdminSessionsPage = lazy(() => import('@/pages/admin/sessions'))
const AdminAuditPage = lazy(() => import('@/pages/admin/audit'))
const AdminConfigPage = lazy(() => import('@/pages/admin/config'))
const AdminAIPage = lazy(() => import('@/pages/admin/ai'))
const AdminSystemPage = lazy(() => import('@/pages/admin/system'))

class ConsoleContent extends Component<{ children?: ReactNode }> {
  state = { failed: false }

  static getDerivedStateFromError() {
    return { failed: true }
  }

  render() {
    if (this.state.failed) {
      return (
        <div role="alert" className="space-y-3 p-4">
          <p>页面加载失败，请刷新后重试。</p>
          <Button onClick={() => window.location.reload()}>刷新页面</Button>
        </div>
      )
    }
    return (
      <Suspense fallback={this.props.children ? <BootSplash /> : <div aria-busy="true"><ListSkeleton rows={3} /></div>}>
        {this.props.children ?? <Outlet />}
      </Suspense>
    )
  }
}

export default function App() {
  return (
    
      <Routes>
        <Route path="/web/login" element={<LoginPage />} />
        <Route path="/web/register" element={<RegisterPage />} />
        <Route path="/web/invite" element={<InvitePage />} />
        <Route path="/web/setup-password" element={<SetupPasswordPage />} />
        <Route path="/web/delete-cancel" element={<DeleteCancelPage />} />
        <Route path="/oauth/authorize" element={<AuthorizePage />} />
        <Route path="/native/:app/:platform/callback" element={<NativeCallback />} />

        <Route element={<RequireAuth />}>
          <Route element={<ConsoleContent><AppShell /></ConsoleContent>}>
            <Route element={<ConsoleContent />}>
              <Route path="/web/console" element={<ConsolePage />} />
              <Route path="/web/console/sessions" element={<SessionsPage />} />
              <Route path="/web/console/passkeys" element={<PasskeysPage />} />
              <Route path="/web/console/security" element={<SecurityPage />} />
              <Route path="/web/console/account" element={<AccountPage />} />
              <Route path="/web/console/connections" element={<ConnectionsPage />} />
              <Route path="/web/console/activity" element={<ActivityPage />} />

              <Route element={<RequireAdmin />}>
                <Route path="/web/admin/overview" element={<AdminOverviewPage />} />
                <Route path="/web/admin/access" element={<AdminAccessPage />} />
                <Route path="/web/admin/sessions" element={<AdminSessionsPage />} />
                <Route path="/web/admin/audit" element={<AdminAuditPage />} />
                <Route path="/web/admin/ai-usage" element={<AdminAIPage />} />
                <Route element={<RequireSuper />}>
                  <Route path="/web/admin" element={<AdminUsersPage />} />
                  <Route path="/web/admin/mail" element={<MailPreviewPage />} />
                  <Route path="/web/admin/users/:uid" element={<AdminUserDetailPage />} />
                  <Route path="/web/admin/config" element={<AdminConfigPage />} />
                  <Route path="/web/admin/system" element={<AdminSystemPage />} />
                </Route>
              </Route>
            </Route>
          </Route>
        </Route>

        <Route path="*" element={<NotFoundPage />} />
      </Routes>
    
  )
}
