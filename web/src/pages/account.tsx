import * as React from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { toast } from 'sonner'
import {
  Download,
  Loader2,
  Save,
  Trash2,
  Upload,
} from 'lucide-react'
import { api } from '@/lib/api'
import { useAuth } from '@/lib/auth'
import { useProfile } from '@/lib/queries'
import type { Profile } from '@/lib/types'
import { LoadError } from '@/components/ui/load-error'
import { ButtonSkeleton, InputSkeleton, LabelSkeleton, Skeleton, SwitchSkeleton } from '@/components/ui/skeleton'
import { PageHeader } from '@/components/ui/page-header'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { PasswordField } from '@/components/ui/password-field'
import { Switch } from '@/components/ui/switch'
import { Tabs, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { Alert, AlertDescription } from '@/components/ui/alert'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Avatar, AvatarFallback, AvatarImage } from '@/components/ui/avatar'
import { AVATAR_PALETTE as PALETTE, avatarDataUrl, initials } from '@/lib/format'
import { cn } from '@/lib/utils'
import { useCodeCooldown } from '@/lib/use-code-cooldown'

async function fileToAvatar(file: File): Promise<string> {
  if (!file.type.startsWith('image/')) throw new Error('请选择图片文件')
  const bitmap = await createImageBitmap(file)
  const max = 512
  const scale = Math.min(1, max / Math.max(bitmap.width, bitmap.height))
  const canvas = document.createElement('canvas')
  canvas.width = Math.round(bitmap.width * scale)
  canvas.height = Math.round(bitmap.height * scale)
  canvas.getContext('2d')!.drawImage(bitmap, 0, 0, canvas.width, canvas.height)
  return canvas.toDataURL('image/jpeg', 0.85).split(',')[1]!
}

export default function AccountPage() {
  const { session, logout } = useAuth()
  const qc = useQueryClient()
  const { data: profile, isLoading, refetch, isError } = useProfile()
  const [draft, setDraft] = React.useState<Partial<Pick<Profile, 'nickname' | 'avatarColor' | 'avatarImage'>>>({})
  const nickname = draft.nickname ?? profile?.nickname ?? ''
  const color = draft.avatarColor ?? profile?.avatarColor ?? 0
  const image = draft.avatarImage === undefined ? profile?.avatarImage ?? null : draft.avatarImage
  const [savingProfile, setSavingProfile] = React.useState(false)
  const [savingNotify, setSavingNotify] = React.useState(false)
  const [processingImage, setProcessingImage] = React.useState(false)
  const [exporting, setExporting] = React.useState(false)
  const locked = !profile || isError || savingProfile || savingNotify || processingImage

  const dirty =
    !!profile &&
    (nickname !== profile.nickname || color !== profile.avatarColor || image !== profile.avatarImage)

  async function saveProfile() {
    if (locked || !dirty) return
    setSavingProfile(true)
    try {
      await qc.cancelQueries({ queryKey: ['profile'] })
      const updated = await api.put<Profile>('/api/profile', { nickname: nickname.trim(), avatarColor: color, avatarImage: image })
      qc.setQueryData(['profile'], updated)
      setDraft({})
      toast.success('资料已保存')
      await qc.invalidateQueries({ queryKey: ['session'] })
    } catch (err) {
      toast.error(err instanceof Error ? err.message : '资料保存失败，请重试')
    } finally {
      setSavingProfile(false)
    }
  }

  async function toggleNotify(next: boolean) {
    if (!profile || locked) return
    setSavingNotify(true)
    try {
      await qc.cancelQueries({ queryKey: ['profile'] })
      const updated = await api.put<Profile>('/api/profile', {
        nickname: profile.nickname,
        avatarColor: profile.avatarColor,
        avatarImage: profile.avatarImage,
        loginNotify: next,
      })
      qc.setQueryData(['profile'], updated)
    } catch (err) {
      toast.error(err instanceof Error ? err.message : '资料保存失败，请重试')
    } finally {
      setSavingNotify(false)
    }
  }

  return (
    <div className="space-y-6">
      <PageHeader title="账号" />

      <Card>
        <CardHeader>
          <CardTitle>个人资料</CardTitle>
          <CardDescription>昵称和头像会显示在控制台与已接入的应用中。</CardDescription>
        </CardHeader>
        <CardContent>
          {isLoading ? (
            <div aria-busy="true" className="space-y-6">
              <div className="flex flex-wrap items-center gap-4">
                <Skeleton className="size-16 shrink-0 rounded-full" />
                <div className="flex flex-wrap gap-2">
                  <ButtonSkeleton size="sm" className="w-24" />
                  <ButtonSkeleton size="sm" className="w-20" />
                </div>
              </div>
              <div className="grid grid-cols-1 items-start gap-4 sm:grid-cols-2">
                <div className="space-y-2">
                  <LabelSkeleton className="w-10" />
                  <InputSkeleton />
                </div>
                <div className="space-y-2">
                  <LabelSkeleton className="w-16" />
                  <div className="flex flex-wrap gap-2">
                    {Array.from({ length: 8 }).map((_, i) => (
                      <Skeleton key={i} className="size-8 shrink-0 rounded-full" />
                    ))}
                  </div>
                </div>
              </div>
              <div className="flex items-center gap-2">
                <ButtonSkeleton className="w-28" />
              </div>
            </div>
          ) : !profile || isError ? (
            <LoadError subject="个人资料" retry={refetch} />
          ) : (
            <fieldset disabled={locked} className="min-w-0 space-y-6">
              <div className="flex flex-wrap items-center gap-4">
                <Avatar className="size-16">
                  <AvatarImage src={avatarDataUrl(image)} alt="" />
                  <AvatarFallback className="text-xl" style={{ background: PALETTE[color] ?? PALETTE[0], color: '#fff' }}>
                    {initials(nickname || session?.email || '?')}
                  </AvatarFallback>
                </Avatar>
                <div className="flex flex-wrap gap-2">
                  <Button variant="outline" size="sm" asChild>
                    <label className={processingImage ? 'pointer-events-none cursor-default opacity-60' : 'cursor-pointer'}>
                      {processingImage ? <Loader2 className="motion-safe:animate-spin" /> : <Upload />}
                      {processingImage ? '处理中…' : '上传头像'}
                      <input
                        type="file"
                        accept="image/*"
                        className="hidden"
                        onChange={async (e) => {
                          const file = e.target.files?.[0]
                          e.target.value = ''
                          if (!file) return
                            setProcessingImage(true)
                            try {
                              const avatarImage = await fileToAvatar(file)
                              setDraft((prev) => ({ ...prev, avatarImage }))
                            } catch (err) {
                              toast.error(err instanceof Error ? err.message : '图片处理失败，请更换图片')
                            } finally {
                              setProcessingImage(false)
                          }
                        }}
                      />
                    </label>
                  </Button>
                  {image && (
                    <Button variant="ghost" size="sm" onClick={() => setDraft({ ...draft, avatarImage: null })}>
                      移除头像
                    </Button>
                  )}
                </div>
              </div>

              <div className={cn('grid grid-cols-1 items-start gap-4', !image && 'sm:grid-cols-2')}>
                <div className="space-y-2">
                  <Label htmlFor="nickname">昵称</Label>
                  <Input
                    id="nickname"
                    value={nickname}
                    maxLength={64}
                    onChange={(e) => setDraft({ ...draft, nickname: e.target.value })}
                    placeholder="留空则显示邮箱前缀"
                  />
                </div>
                {/* 底色只是「没有头像时」的首字占位底色：有照片时这组控件没有任何作用，收起来。 */}
                {!image && (
                  <div className="space-y-2">
                    <Label>头像底色</Label>
                    <div className="flex flex-wrap gap-2">
                      {PALETTE.map((hex, i) => (
                        <button
                          key={hex}
                          type="button"
                          aria-label={`头像底色 ${i + 1}`}
                          aria-pressed={color === i}
                          onClick={() => setDraft({ ...draft, avatarColor: i })}
                          className={cn(
                            'relative size-8 rounded-full ring-2 ring-offset-2 ring-offset-background transition-[box-shadow] duration-[var(--motion-fast)] ease-[var(--ease-standard)] after:absolute after:-inset-1 after:content-[""]',
                            color === i ? 'ring-foreground' : 'ring-transparent',
                          )}
                          style={{ background: hex }}
                        />
                      ))}
                    </div>
                  </div>
                )}
              </div>

              <div className="flex items-center gap-2">
                <Button onClick={saveProfile} disabled={!dirty || savingProfile}>
                  {savingProfile ? <Loader2 className="motion-safe:animate-spin" /> : <Save />} 保存资料
                </Button>
              </div>
            </fieldset>
          )}
        </CardContent>
      </Card>

      <Card>
        <CardHeader>
          <CardTitle>登录邮箱</CardTitle>
          <CardDescription>当前：{session?.email}。修改后新旧邮箱都会收到通知。</CardDescription>
        </CardHeader>
        <CardContent>
          <ChangeEmailForm />
        </CardContent>
      </Card>

      <Card>
        <CardHeader>
          <CardTitle>修改密码</CardTitle>
          <CardDescription>修改密码成功后其他设备会被登出，本机保持登录。</CardDescription>
        </CardHeader>
        <CardContent>
          <ChangePasswordForm />
        </CardContent>
      </Card>

      <Card>
        <CardHeader>
          <CardTitle>登录提醒</CardTitle>
          <CardDescription>关闭后，新设备登录不再发邮件提醒。</CardDescription>
        </CardHeader>
        <CardContent>
          <label className="flex items-center justify-between gap-4">
            <span className="text-sm">新设备登录邮件</span>
            {profile && !isError ? (
              <Switch disabled={locked} aria-busy={savingNotify} checked={profile.loginNotify} onCheckedChange={(v) => void toggleNotify(v)} />
            ) : isLoading ? <SwitchSkeleton /> : <span className="text-sm">暂不可用</span>}
          </label>
        </CardContent>
      </Card>

      <Card>
        <CardHeader>
          <CardTitle>数据与隐私</CardTitle>
          <CardDescription>文件含邮箱、会话 IP 与安全活动，请妥善保管；导出前需重新验证。</CardDescription>
        </CardHeader>
        <CardContent>
          <Button
            variant="outline"
            disabled={exporting}
            aria-busy={exporting || undefined}
            onClick={async () => {
              setExporting(true)
              try {
                const data = await api.post<unknown>('/api/account/export')
                const blob = new Blob([JSON.stringify(data, null, 2)], { type: 'application/json' })
                const url = URL.createObjectURL(blob)
                const a = document.createElement('a')
                a.href = url
                a.download = `auth-export-${new Date().toISOString().slice(0, 10)}.json`
                a.click()
                URL.revokeObjectURL(url)
                toast.success('已开始下载')
              } catch (err) {
                toast.error(err instanceof Error ? err.message : '导出失败，请重试')
              } finally {
                setExporting(false)
              }
            }}
          >
            {exporting ? <Loader2 className="motion-safe:animate-spin" /> : <Download />} {exporting ? '正在导出…' : '导出数据'}
          </Button>
        </CardContent>
      </Card>

      <Card className="border-destructive/30">
        <CardHeader>
          <CardTitle className="text-destructive">注销账号</CardTitle>
          <CardDescription>
            提交后进入 7 天宽限期，期间可用邮件里的链接撤销；到期后账号资料与各应用中的业务数据会一起删除。
          </CardDescription>
        </CardHeader>
        <CardContent>
          <DeleteAccount
            email={session?.email ?? ''}
            onDone={() => void logout()}
          />
        </CardContent>
      </Card>
    </div>
  )
}

function ChangePasswordForm() {
  const { session } = useAuth()
  const cooldown = useCodeCooldown(session?.email ?? '')
  const [mode, setMode] = React.useState<'old' | 'code'>('old')
  const [oldPw, setOldPw] = React.useState('')
  const [newPw, setNewPw] = React.useState('')
  const [confirm, setConfirm] = React.useState('')
  const [code, setCode] = React.useState('')
  const [busy, setBusy] = React.useState(false)
  const [sendingCode, setSendingCode] = React.useState(false)
  const [error, setError] = React.useState('')

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    setError('')
    if (Array.from(newPw).length < 8) return setError('新密码至少 8 位')
    if (newPw !== confirm) return setError('两次输入的新密码不一致')
    setBusy(true)
    try {
      if (mode === 'old') {
        await api.post('/auth/change-password', { oldPassword: oldPw, newPassword: newPw })
      } else {
        await api.post('/auth/change-password-code', { code: code.trim(), password: newPw })
      }
      toast.success('密码已更新')
      setOldPw('')
      setNewPw('')
      setConfirm('')
      setCode('')
    } catch (err) {
      setError(err instanceof Error ? err.message : '密码修改失败，请重试')
    } finally {
      setBusy(false)
    }
  }

  return (
    <Tabs value={mode} onValueChange={(v) => { setMode(v as 'old' | 'code'); setError('') }}>
      <TabsList>
        <TabsTrigger value="old">原密码</TabsTrigger>
        <TabsTrigger value="code">邮箱验证码</TabsTrigger>
      </TabsList>
      <form onSubmit={submit} className="mt-3 space-y-3">
        {error && (
          <Alert variant="destructive">
            <AlertDescription>{error}</AlertDescription>
          </Alert>
        )}
        {mode === 'old' ? (
          <PasswordField
            id="old-pw"
            label="当前密码"
            autoComplete="current-password"
            value={oldPw}
            onValueChange={setOldPw}
          />
        ) : (
          <div className="space-y-2">
            <Label htmlFor="pw-code">邮箱验证码</Label>
            <div className="flex gap-2">
              <Input id="pw-code" value={code} onChange={(e) => setCode(e.target.value)} className="flex-1" />
              <Button
                type="button"
                variant="outline"
                disabled={cooldown.active || sendingCode}
                onClick={async () => {
                  setSendingCode(true)
                  try {
                    await api.post('/auth/send-change-code', {})
                    cooldown.start(60)
                    toast.success('验证码已发送，5 分钟内有效')
                  } catch (e) {
                    const message = e instanceof Error ? e.message : '验证码发送失败，请重试'
                    cooldown.startFromMessage(message)
                    toast.error(message)
                  } finally {
                    setSendingCode(false)
                  }
                }}
              >
                {sendingCode && <Loader2 className="motion-safe:animate-spin" />}
                {cooldown.active ? `${cooldown.left} 秒后重发` : '发送验证码'}
              </Button>
            </div>
          </div>
        )}
        <div className="grid grid-cols-1 items-start gap-4 sm:grid-cols-2">
          <PasswordField
            id="new-pw"
            label="新密码"
            autoComplete="new-password"
            minLength={8}
            value={newPw}
            onValueChange={setNewPw}
          />
          <PasswordField
            id="new-pw2"
            label="确认新密码"
            autoComplete="new-password"
            value={confirm}
            onValueChange={setConfirm}
          />
        </div>
        <Button type="submit" disabled={busy || Array.from(newPw).length < 8}>
          {busy && <Loader2 className="motion-safe:animate-spin" />} 修改密码
        </Button>
      </form>
    </Tabs>
  )
}

function ChangeEmailForm() {
  const qc = useQueryClient()
  const [email, setEmail] = React.useState('')
  const cooldown = useCodeCooldown(email)
  const [code, setCode] = React.useState('')
  const [password, setPassword] = React.useState('')
  const [busy, setBusy] = React.useState(false)
  const [sendingCode, setSendingCode] = React.useState(false)
  const [error, setError] = React.useState('')

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    setError('')
    setBusy(true)
    try {
      await api.post('/auth/change-email', { password, email: email.trim(), code: code.trim() })
      toast.success('邮箱已修改')
      setEmail('')
      setCode('')
      setPassword('')
      await qc.invalidateQueries({ queryKey: ['session'] })
    } catch (err) {
      setError(err instanceof Error ? err.message : '邮箱修改失败，请重试')
    } finally {
      setBusy(false)
    }
  }

  return (
    <form onSubmit={submit} className="space-y-3">
      {error && (
        <Alert variant="destructive">
          <AlertDescription>{error}</AlertDescription>
        </Alert>
      )}
      <div className="grid grid-cols-1 items-start gap-4 sm:grid-cols-2">
        <div className="space-y-2">
          <Label htmlFor="new-email">新邮箱</Label>
          <Input id="new-email" type="email" value={email} onChange={(e) => setEmail(e.target.value)} required />
        </div>
        <div className="space-y-2">
          <Label htmlFor="email-code">验证码</Label>
          <div className="flex gap-2">
            <Input id="email-code" value={code} onChange={(e) => setCode(e.target.value)} className="flex-1" required />
            <Button
              type="button"
              variant="outline"
              disabled={!email.trim() || cooldown.active || sendingCode}
              onClick={async () => {
                setSendingCode(true)
                try {
                  await api.post('/auth/send-change-email-code', { email: email.trim() })
                  cooldown.start(60)
                  toast.success('验证码已发送，5 分钟内有效')
                } catch (err) {
                  const message = err instanceof Error ? err.message : '验证码发送失败，请重试'
                  cooldown.startFromMessage(message)
                  toast.error(message)
                } finally {
                  setSendingCode(false)
                }
              }}
            >
              {sendingCode && <Loader2 className="motion-safe:animate-spin" />}
              {cooldown.active ? `${cooldown.left} 秒后重发` : '发送验证码'}
            </Button>
          </div>
        </div>
      </div>
      <PasswordField
        id="email-pw"
        label="当前密码"
        autoComplete="current-password"
        value={password}
        onValueChange={setPassword}
        required
      />
      <Button type="submit" variant="outline" disabled={busy || !email || !code || !password}>
        {busy && <Loader2 className="motion-safe:animate-spin" />} 修改邮箱
      </Button>
    </form>
  )
}

function DeleteAccount({ email, onDone }: { email: string; onDone: () => void }) {
  const cooldown = useCodeCooldown(email)
  const [open, setOpen] = React.useState(false)
  const [code, setCode] = React.useState('')
  const [phrase, setPhrase] = React.useState('')
  const [busy, setBusy] = React.useState(false)
  const [sendingCode, setSendingCode] = React.useState(false)
  const [error, setError] = React.useState('')

  async function submit() {
    if (phrase !== '注销') return
    setBusy(true)
    setError('')
    try {
      await api.post('/auth/delete', { email, code: code.trim() })
      toast.success('注销申请已提交，7 天内可撤销')
      onDone()
    } catch (err) {
      setError(err instanceof Error ? err.message : '注销申请提交失败，请重试')
    } finally {
      setBusy(false)
    }
  }

  return (
    <>
      <Button variant="outline" className="text-destructive" onClick={() => setOpen(true)}>
        <Trash2 /> 注销账号
      </Button>
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>注销账号？</DialogTitle>
            <DialogDescription>
              提交后 7 天内可撤销，期间所有设备退出登录；到期后账号与各应用中的业务数据一并删除。
            </DialogDescription>
          </DialogHeader>
          <div className="space-y-3">
            {error && (
              <Alert variant="destructive">
                <AlertDescription>{error}</AlertDescription>
              </Alert>
            )}
            <div className="space-y-2">
              <Label htmlFor="del-code">邮箱验证码</Label>
              <div className="flex gap-2">
                <Input id="del-code" value={code} onChange={(e) => setCode(e.target.value)} className="flex-1" />
                <Button
                  type="button"
                  variant="outline"
                  disabled={cooldown.active || sendingCode}
                  onClick={async () => {
                    setSendingCode(true)
                    try {
                      await api.post('/auth/send-code', { email, purpose: 'delete' })
                      cooldown.start(60)
                      toast.success('验证码已发送，5 分钟内有效')
                    } catch (err) {
                      const message = err instanceof Error ? err.message : '验证码发送失败，请重试'
                      cooldown.startFromMessage(message)
                      toast.error(message)
                    } finally {
                      setSendingCode(false)
                    }
                  }}
                >
                  {sendingCode && <Loader2 className="motion-safe:animate-spin" />}
                  {cooldown.active ? `${cooldown.left} 秒后重发` : '发送注销验证码'}
                </Button>
              </div>
            </div>
            <div className="space-y-2">
              <Label htmlFor="del-phrase">输入注销以确认</Label>
              <Input id="del-phrase" value={phrase} onChange={(e) => setPhrase(e.target.value)} placeholder="注销" />
            </div>
          </div>
          <DialogFooter>
            <Button variant="outline" onClick={() => setOpen(false)} disabled={busy}>
              取消
            </Button>
            <Button variant="destructive" disabled={busy || phrase !== '注销' || !code} onClick={submit}>
              {busy && <Loader2 className="motion-safe:animate-spin" />} 永久注销账号
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </>
  )
}
