import * as React from 'react'
import { Check, Copy } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { toast } from 'sonner'

export function CopyButton({
  value,
  label = '复制',
  className,
  size = 'icon',
}: {
  value: string
  label?: string
  className?: string
  size?: 'icon' | 'sm' | 'default'
}) {
  const [done, setDone] = React.useState(false)
  const timer = React.useRef<number | null>(null)

  React.useEffect(
    () => () => {
      if (timer.current !== null) window.clearTimeout(timer.current)
    },
    [],
  )

  async function copy() {
    try {
      await navigator.clipboard.writeText(value)
      setDone(true)
      toast.success('已复制')
      if (timer.current !== null) window.clearTimeout(timer.current)
      timer.current = window.setTimeout(() => {
        timer.current = null
        setDone(false)
      }, 1500)
    } catch {
      toast.error('复制失败，请手动选择文本')
    }
  }
  return (
    <Button
      type="button"
      variant="ghost"
      size={size}
      className={className}
      onClick={copy}
      aria-label={label}
      title={label}
    >
      <span key={done ? 'done' : 'idle'} className="icon-swap inline-flex">
        {done ? <Check /> : <Copy />}
      </span>
    </Button>
  )
}
