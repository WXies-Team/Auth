import * as React from 'react'

const STORAGE_PREFIX = 'auth.codeCooldown.'

/**
 * 60 秒验证码冷却。服务端按邮箱跨用途统一限流；这里把剩余时间持久化到
 * localStorage，刷新/换页面后仍显示倒计时，按钮不会假装可以重发。
 */
export function useCodeCooldown(email: string, seconds = 60) {
  const key = STORAGE_PREFIX + email.trim().toLowerCase()
  const [until, setUntil] = React.useState(0)
  const [left, setLeft] = React.useState(0)

  React.useEffect(() => {
    const saved = Number(window.localStorage.getItem(key) ?? 0)
    setUntil(Number.isFinite(saved) && saved > Date.now() ? saved : 0)
  }, [key])

  React.useEffect(() => {
    if (!until) {
      setLeft(0)
      return
    }
    const tick = () => {
      const next = Math.max(0, Math.ceil((until - Date.now()) / 1000))
      setLeft(next)
      if (next === 0) {
        window.localStorage.removeItem(key)
        setUntil(0)
      }
    }
    tick()
    const id = window.setInterval(tick, 250)
    return () => window.clearInterval(id)
  }, [until, key])

  const start = React.useCallback(
    (value = seconds) => {
      const end = Date.now() + value * 1000
      window.localStorage.setItem(key, String(end))
      setUntil(end)
    },
    [key, seconds],
  )

  const startFromMessage = React.useCallback(
    (message: string) => {
      const match = /(\d+)\s*秒/.exec(message)
      if (match) start(Number(match[1]))
    },
    [start],
  )

  return { left, active: left > 0, start, startFromMessage }
}
