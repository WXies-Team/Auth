import type { ReactNode } from 'react'
import { Navigate, Outlet, useLocation } from 'react-router-dom'
import { LoadError } from '@/components/ui/load-error'
import { useAuth } from '@/lib/auth'
import { cn } from '@/lib/utils'

export function BootSplash() {
  return (
    <div className="boot-splash bg-background flex min-h-dvh flex-col items-center justify-center gap-3" aria-busy="true">
      <div className="flex items-center gap-2">
        <img src={`/icons/icon.svg?v=${__ICON_V__}`} alt="" className="mark-shadow-sm size-8" />
        <span className="text-lg font-semibold tracking-tight">Auth</span>
      </div>
      <span className="bg-muted relative h-0.5 w-24 overflow-hidden rounded-full">
        <span className="bg-primary absolute inset-y-0 w-1/3 rounded-full motion-safe:animate-[boot-slide_var(--motion-boot-slide)_ease-in-out_infinite]" />
      </span>
    </div>
  )
}

export function RequireAuth() {
  const { session, loading, sessionError, refresh, loggingOut } = useAuth()
  const location = useLocation()
  if (loading) return <BootSplash />
  if (loggingOut) return <AuthLayout><p role="status" className="text-center text-sm">正在退出登录…</p></AuthLayout>
  if (!session && sessionError) return <AuthLayout><LoadError subject="登录状态" retry={refresh} /></AuthLayout>
  if (!session) {
    const next = encodeURIComponent(location.pathname + location.search)
    return <Navigate to={`/web/login?next=${next}`} replace />
  }
  return <Outlet />
}

export function AuthLayout({ children, wide = false }: { children: ReactNode; wide?: boolean }) {
  return (
    <div className="auth-bg flex min-h-dvh flex-col items-center justify-center p-4 pt-[max(1rem,env(safe-area-inset-top))] pb-[max(1rem,env(safe-area-inset-bottom))]">
      {children ? (
        <div className="page-enter flex w-full flex-col items-center">
          <div className="mb-6 flex items-center gap-2">
            <img src={`/icons/icon.svg?v=${__ICON_V__}`} alt="" className="mark-shadow-sm size-8" />
            <span className="text-lg font-semibold tracking-tight">Auth</span>
          </div>
          <div className={cn('w-full', wide ? 'max-w-md' : 'max-w-sm')}>{children}</div>
        </div>
      ) : null}
    </div>
  )
}
