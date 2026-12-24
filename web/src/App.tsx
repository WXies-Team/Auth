import { Component, lazy, Suspense, use, useEffect, useState, type ComponentType, type ReactNode } from 'react'
import { Outlet, Route, Routes, matchPath, useLocation } from 'react-router-dom'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardHeader } from '@/components/ui/card'
import { Skeleton } from '@/components/ui/skeleton'
import { BootSplash, RequireAuth } from '@/components/layout/auth-layout'
import { useAuth } from '@/lib/auth'
import type { WebSession } from '@/lib/types'

import LoginPage from '@/pages/login'
import RegisterPage from '@/pages/register'
import InvitePage from '@/pages/invite'
import SetupPasswordPage from '@/pages/setup-password'
import DeleteCancelPage from '@/pages/delete-cancel'
import AuthorizePage from '@/pages/authorize'
import NativeCallback from '@/pages/native-callback'
import NotFoundPage from '@/pages/not-found'

// 同一加载函数既给懒组件用，也用于登录确认后的并行预载：只发一次请求，
// 失败状态由 AppShell / 页面组件抛出并交给下面的 ConsoleContent 错误边界。
function cachedImport<T>(load: () => Promise<T>): () => Promise<T> {
  let promise: Promise<T> | null = null
  return () => {
    if (!promise) {
      promise = load()
      promise.catch(() => {})
    }
    return promise
  }
}

const loadAppShell = cachedImport(() => import('@/components/layout/app-shell'))
const AppShell = lazy(() => loadAppShell().then(({ AppShell }) => ({ default: AppShell })))
const RequireAdmin = lazy(() => loadAppShell().then(({ RequireAdmin }) => ({ default: RequireAdmin })))
const RequireSuper = lazy(() => loadAppShell().then(({ RequireSuper }) => ({ default: RequireSuper })))

type Access = 'user' | 'admin' | 'super'

function consolePage(path: string, load: () => Promise<{ default: ComponentType }>, access: Access) {
  const loadModule = cachedImport(load)
  let mod: { default: ComponentType } | null = null
  let failed: unknown = null
  const start = () => {
    const promise = loadModule()
    promise.then(
      (loaded) => {
        mod = loaded
      },
      (error) => {
        failed = error
      },
    )
    return promise
  }
  // 预载已完成时同步返回组件，避免第二次 Suspense（React.lazy 首次渲染仍会挂起一拍）；
  // 未预载（如点击导航到新页面）时抛出同一个加载 promise，交给内层骨架等待。
  function Page() {
    if (failed) throw failed
    if (!mod) throw start()
    const Component = mod.default
    return <Component />
  }
  return { path, access, load: start, Component: Page }
}

const userPages = [
  consolePage('/web/console', () => import('@/pages/console'), 'user'),
  consolePage('/web/console/sessions', () => import('@/pages/sessions'), 'user'),
  consolePage('/web/console/passkeys', () => import('@/pages/passkeys'), 'user'),
  consolePage('/web/console/security', () => import('@/pages/security'), 'user'),
  consolePage('/web/console/account', () => import('@/pages/account'), 'user'),
  consolePage('/web/console/connections', () => import('@/pages/connections'), 'user'),
  consolePage('/web/console/activity', () => import('@/pages/activity'), 'user'),
]

const adminPages = [
  consolePage('/web/admin/overview', () => import('@/pages/admin/overview'), 'admin'),
  consolePage('/web/admin/access', () => import('@/pages/admin/access'), 'admin'),
  consolePage('/web/admin/sessions', () => import('@/pages/admin/sessions'), 'admin'),
  consolePage('/web/admin/audit', () => import('@/pages/admin/audit'), 'admin'),
  consolePage('/web/admin/ai-usage', () => import('@/pages/admin/ai'), 'admin'),
]

const superPages = [
  consolePage('/web/admin', () => import('@/pages/admin/users'), 'super'),
  consolePage('/web/admin/mail', () => import('@/pages/admin/mail-preview'), 'super'),
  consolePage('/web/admin/users/:uid', () => import('@/pages/admin/user-detail'), 'super'),
  consolePage('/web/admin/config', () => import('@/pages/admin/config'), 'super'),
  consolePage('/web/admin/system', () => import('@/pages/admin/system'), 'super'),
]

const allPages = [...userPages, ...adminPages, ...superPages]

function canPreload(access: Access, session: WebSession): boolean {
  if (access === 'user') return true
  if (session.role !== 'admin' && session.role !== 'super') return false
  if (!session.totpEnabled && session.passkeyCount === 0) return false
  if (access === 'super' && session.role !== 'super') return false
  return true
}

const readyRoutes = new Map<string, Promise<void>>()

function settled(promise: Promise<unknown>): Promise<void> {
  return promise.then(
    () => {},
    () => {},
  )
}

// 只在 RequireAuth 放行后调用：公共入口仍不包含 AppShell。
// 外壳与命中的页面模块在同一轮并行启动，并由 ConsoleEntry 等两者都落定后再渲染，
// 避免嵌套 Suspense 先提交外壳、页面再串行追一轮 RTT。拒绝仍留给懒组件抛给错误边界。
function preloadConsoleRoute(pathname: string, session: WebSession): Promise<void> {
  const page = allPages.find((item) => matchPath({ path: item.path, end: true }, pathname))
  const allowed = !!page && canPreload(page.access, session)
  const key = `${pathname}:${allowed ? 'page' : 'shell'}`
  const existing = readyRoutes.get(key)
  if (existing) return existing
  const shellReady = settled(loadAppShell())
  const pageReady = allowed ? settled(page.load()) : Promise.resolve()
  const ready = Promise.all([shellReady, pageReady]).then(() => {})
  readyRoutes.set(key, ready)
  return ready
}

function ConsoleReady({ ready }: { ready: Promise<void> | null }) {
  const [initial, setInitial] = useState(true)
  useEffect(() => {
    setInitial(false)
  }, [])
  if (initial && ready) use(ready)
  return <AppShell />
}

function ConsoleEntry() {
  const location = useLocation()
  const { session } = useAuth()
  const ready = session ? preloadConsoleRoute(location.pathname, session) : null
  return (
    <ConsoleContent>
      <ConsoleReady ready={ready} />
    </ConsoleContent>
  )
}

function RouteFallbackSkeleton() {
  return (
    <div aria-busy="true" className="space-y-6">
      <div className="flex flex-wrap items-start justify-between gap-4">
        <div className="min-w-0 space-y-2">
          <Skeleton className="h-8 w-32" />
          <Skeleton className="h-5 w-64 max-w-full" />
        </div>
        <Skeleton className="h-10 w-24 rounded-md sm:h-9" />
      </div>
      <Card aria-hidden="true">
        <CardHeader>
          <Skeleton className="h-4 w-24" />
          <Skeleton className="h-5 w-3/4" />
        </CardHeader>
        <CardContent className="p-0">
          <div className="divide-y">
            {[0, 1, 2].map((i) => (
              <div key={i} className="flex items-start gap-3 px-4 py-4 sm:px-6">
                <Skeleton className="size-9 shrink-0 rounded-md" />
                <div className="min-w-0 flex-1 space-y-1">
                  <Skeleton className={i % 2 === 0 ? 'h-5 w-2/5' : 'h-5 w-1/3'} />
                  <Skeleton className="h-4 w-3/5" />
                  <Skeleton className="h-4 w-1/3" />
                </div>
              </div>
            ))}
          </div>
        </CardContent>
      </Card>
    </div>
  )
}

class ConsoleContent extends Component<{ children?: ReactNode }> {
  state = { failed: false }

  static getDerivedStateFromError() {
    return { failed: true }
  }

  render() {
    if (this.state.failed) {
      return (
        <div role="alert" className="space-y-3 p-4">
          <p>页面加载失败</p>
          <Button onClick={() => window.location.reload()}>刷新页面</Button>
        </div>
      )
    }
    return (
      <Suspense fallback={this.props.children ? <BootSplash /> : <RouteFallbackSkeleton />}>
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
        <Route element={<ConsoleEntry />}>
          <Route element={<ConsoleContent />}>
            {userPages.map(({ path, Component }) => (
              <Route key={path} path={path} element={<Component />} />
            ))}

            <Route element={<RequireAdmin />}>
              {adminPages.map(({ path, Component }) => (
                <Route key={path} path={path} element={<Component />} />
              ))}
              <Route element={<RequireSuper />}>
                {superPages.map(({ path, Component }) => (
                  <Route key={path} path={path} element={<Component />} />
                ))}
              </Route>
            </Route>
          </Route>
        </Route>
      </Route>

      <Route path="*" element={<NotFoundPage />} />
    </Routes>
  )
}
