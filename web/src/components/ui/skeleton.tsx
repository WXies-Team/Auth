import { cn } from '@/lib/utils'

export function Skeleton({ className, ...props }: React.ComponentProps<'div'>) {
  // aria-hidden：骨架是纯视觉占位；读屏靠页面自己的加载态/实时区域，不读一堆空 div。
  return <div aria-hidden="true" className={cn('bg-muted skeleton rounded-md', className)} {...props} />
}

// 以下几何占位与真实组件的盒模型逐项对齐，页面骨架直接复用，避免各处写错高度。
// Badge：border + px-2 py-1 + text-xs（行高 16）→ 26px。
export function BadgeSkeleton({ className }: { className?: string }) {
  return <Skeleton className={cn('h-[26px] w-14 shrink-0 rounded-md', className)} />
}

// Switch：h-5 w-9 rounded-full。
export function SwitchSkeleton({ className }: { className?: string }) {
  return <Skeleton className={cn('h-5 w-9 shrink-0 rounded-full', className)} />
}

// 图标按钮（Button size=icon）：size-9 max-sm:size-10。
export function IconButtonSkeleton({ className }: { className?: string }) {
  return <Skeleton className={cn('size-10 shrink-0 rounded-md sm:size-9', className)} />
}

// 普通按钮：default h-10 sm:h-9，sm h-10 sm:h-8，icon size-10 sm:size-9。
export function ButtonSkeleton({
  size = 'default',
  className,
}: {
  size?: 'default' | 'sm' | 'icon'
  className?: string
}) {
  const sizeClass =
    size === 'icon'
      ? 'size-10 shrink-0 sm:size-9'
      : size === 'sm'
        ? 'h-10 shrink-0 sm:h-8'
        : 'h-10 shrink-0 sm:h-9'
  return <Skeleton className={cn('rounded-md', sizeClass, className)} />
}

// 字段标签（Label）：text-sm leading-none → 14px。
export function LabelSkeleton({ className }: { className?: string }) {
  return <Skeleton className={cn('h-3.5 shrink-0', className)} />
}

// 输入框（Input/Select）：h-10 sm:h-9 w-full rounded-md。
export function InputSkeleton({ className }: { className?: string }) {
  return <Skeleton className={cn('h-10 w-full rounded-md sm:h-9', className)} />
}
