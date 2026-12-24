import * as React from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { toast } from 'sonner'
import { Fingerprint, Loader2, Pencil, Trash2 } from 'lucide-react'
import { api } from '@/lib/api'
import { usePasskeys } from '@/lib/queries'
import { registerPasskey } from '@/lib/webauthn'
import type { Passkey } from '@/lib/types'
import { dateTime, relativeTime } from '@/lib/format'
import { PageHeader } from '@/components/ui/page-header'
import { Card, CardContent } from '@/components/ui/card'
import { Button } from '@/components/ui/button'
import { Badge } from '@/components/ui/badge'
import { BadgeSkeleton, IconButtonSkeleton, Skeleton } from '@/components/ui/skeleton'
import { LoadError } from '@/components/ui/load-error'
import { useLoadingSkeleton } from '@/lib/use-loading'
import { EmptyState } from '@/components/ui/empty-state'
import { ConfirmDialog } from '@/components/ui/confirm-dialog'
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Alert, AlertDescription } from '@/components/ui/alert'

function PasskeysSkeleton({ rows = 2 }: { rows?: number }) {
  return (
    <div aria-hidden="true" className="divide-y">
      {Array.from({ length: rows }).map((_, i) => (
        <div key={i} className="flex flex-wrap items-center gap-3 px-4 py-4 sm:px-6">
          <Skeleton className="size-9 shrink-0 rounded-md" />
          <div className="min-w-0 flex-1">
            <div className="flex flex-wrap items-center gap-2">
              <Skeleton className={i === 0 ? 'h-5 w-24' : 'h-5 w-28'} />
              {i === 0 && (
                <>
                  <BadgeSkeleton className="w-12" />
                  <BadgeSkeleton className="w-14" />
                </>
              )}
            </div>
            <Skeleton className="h-4 w-3/4" />
            <Skeleton className="h-4 w-1/2 sm:hidden" />
          </div>
          <IconButtonSkeleton />
          <IconButtonSkeleton />
        </div>
      ))}
    </div>
  )
}

export default function PasskeysPage() {
  const qc = useQueryClient()
  const { data, isLoading, refetch } = usePasskeys()
  const showSkeleton = useLoadingSkeleton(isLoading, 300, 200)
  const [adding, setAdding] = React.useState(false)
  const [renaming, setRenaming] = React.useState<Passkey | null>(null)
  const [name, setName] = React.useState('')
  const [deleting, setDeleting] = React.useState<Passkey | null>(null)
  const [busy, setBusy] = React.useState(false)
  const [error, setError] = React.useState('')

  const rows = data ?? []

  async function add() {
    setError('')
    setAdding(true)
    try {
      await registerPasskey()
      toast.success('Passkey 已添加')
      await qc.invalidateQueries({ queryKey: ['passkeys'] })
      await qc.invalidateQueries({ queryKey: ['session'] })
    } catch (err) {
      const n = (err as DOMException)?.name
      if (n !== 'NotAllowedError' && n !== 'AbortError') {
        setError(err instanceof Error ? err.message : 'Passkey 添加失败，请重试；仍失败请更换浏览器')
      }
    } finally {
      setAdding(false)
    }
  }

  async function rename() {
    if (!renaming || !name.trim()) return
    setBusy(true)
    try {
      await api.patch(`/api/passkeys/${renaming.id}`, { name: name.trim() })
      toast.success('名称已保存')
      setRenaming(null)
      await qc.invalidateQueries({ queryKey: ['passkeys'] })
    } catch (err) {
      toast.error(err instanceof Error ? err.message : '重命名失败，请重试')
    } finally {
      setBusy(false)
    }
  }

  async function remove() {
    if (!deleting) return
    setBusy(true)
    try {
      await api.del(`/api/passkeys/${deleting.id}`)
      toast.success('Passkey 已删除')
      setDeleting(null)
      await qc.invalidateQueries({ queryKey: ['passkeys'] })
      await qc.invalidateQueries({ queryKey: ['session'] })
    } catch (err) {
      toast.error(err instanceof Error ? err.message : '删除失败，请重试')
    } finally {
      setBusy(false)
    }
  }

  return (
    <div className="space-y-6">
      <PageHeader
        title="Passkey"
        actions={
          <Button onClick={add} disabled={adding || !window.PublicKeyCredential}>
            {adding ? <Loader2 className="motion-safe:animate-spin" /> : <Fingerprint />} 添加 Passkey
          </Button>
        }
      />

      {error && (
        <Alert variant="destructive">
          <AlertDescription>{error}</AlertDescription>
        </Alert>
      )}

      <Card>
        <CardContent className="p-0">
          {showSkeleton ? (
            <PasskeysSkeleton rows={2} />
          ) : !data ? (
            isLoading ? null : <LoadError subject="Passkey" retry={refetch} />
          ) : rows.length === 0 ? (
            <EmptyState
              icon={Fingerprint}
              title="还没有 Passkey"
              description="用本机指纹、面容或外接安全密钥登录。"
              action={
                <Button onClick={add} disabled={adding}>
                  {adding ? <Loader2 className="motion-safe:animate-spin" /> : <Fingerprint />} 添加 Passkey
                </Button>
              }
            />
          ) : (
            <ul className="divide-y">
              {rows.map((row) => (
                <li key={row.id} className="flex flex-wrap items-center gap-3 px-4 py-4 sm:px-6">
                  <div className="bg-muted flex size-9 shrink-0 items-center justify-center rounded-md">
                    <Fingerprint className="size-4" />
                  </div>
                  <div className="min-w-0 flex-1">
                    <p className="flex flex-wrap items-center gap-2 text-sm font-medium [overflow-wrap:anywhere]">
                      {row.name}
                      {row.current && <Badge variant="secondary">本机</Badge>}
                      {row.backupState ? (
                        <Badge variant="success" title="随 iCloud 或 Google 账户同步，换设备可直接使用">已同步</Badge>
                      ) : row.backupEligible ? (
                        <Badge variant="outline" title="随 iCloud 或 Google 账户同步，换设备可直接使用">可同步</Badge>
                      ) : null}
                    </p>
                    <p className="text-muted-foreground text-xs [overflow-wrap:anywhere]">
                      添加于 {dateTime(row.createdAt)} · 最近使用 {relativeTime(row.lastUsedAt)}
                    </p>
                  </div>
                  <Button
                    variant="ghost"
                    size="icon"
                    aria-label={`给 ${row.name} 改名`}
                    onClick={() => {
                      setRenaming(row)
                      setName(row.name)
                    }}
                  >
                    <Pencil />
                  </Button>
                  <Button
                    variant="ghost"
                    size="icon"
                    aria-label={`删除 ${row.name}`}
                    className="text-destructive"
                    onClick={() => setDeleting(row)}
                  >
                    <Trash2 />
                  </Button>
                </li>
              ))}
            </ul>
          )}
        </CardContent>
      </Card>

      <Dialog open={!!renaming} onOpenChange={(v) => !v && setRenaming(null)}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>重命名 Passkey</DialogTitle>
          </DialogHeader>
          <div className="space-y-2">
            <Label htmlFor="pk-name">名称</Label>
            <Input id="pk-name" autoFocus value={name} maxLength={64} onChange={(e) => setName(e.target.value)} />
          </div>
          <DialogFooter>
            <Button variant="outline" onClick={() => setRenaming(null)}>
              取消
            </Button>
            <Button onClick={rename} disabled={busy || !name.trim()}>
              {busy && <Loader2 className="motion-safe:animate-spin" />} 保存名称
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <ConfirmDialog
        open={!!deleting}
        onOpenChange={(v) => !v && setDeleting(null)}
        title={`删除 ${deleting?.name ?? ''}？`}
        description="删除后这把 Passkey 立即不能用于登录；若这是唯一登录方式，将无法再登录。"
        confirmLabel="删除 Passkey"
        destructive
        busy={busy}
        onConfirm={remove}
      />
    </div>
  )
}
