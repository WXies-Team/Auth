import { Button } from './button'

export function LoadError({ subject, retry }: { subject: string; retry: () => void }) {
  return (
    <div role="alert" className="flex flex-wrap items-center justify-between gap-3 p-4 text-sm">
      <span>暂时无法加载{subject}</span>
      <Button variant="outline" onClick={() => retry()}>重试</Button>
    </div>
  )
}
