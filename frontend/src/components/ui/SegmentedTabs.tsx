import type { ReactNode } from 'react'

export interface SegmentedTabOption<T extends string> {
  value: T
  content: ReactNode
  ariaLabel?: string
  title?: string
  className?: string
}

interface Props<T extends string> {
  value: T
  onChange: (value: T) => void
  options: readonly SegmentedTabOption<T>[]
  ariaLabel: string
  className: string
  tabClassName?: string
  orientation?: 'horizontal' | 'vertical'
}

export default function SegmentedTabs<T extends string>({
  value,
  onChange,
  options,
  ariaLabel,
  className,
  tabClassName = '',
  orientation = 'horizontal',
}: Props<T>) {
  return (
    <div
      className={className}
      role="tablist"
      aria-label={ariaLabel}
      aria-orientation={orientation}
    >
      {options.map((option, index) => {
        const selected = value === option.value
        // With no tab selected (another control shows the page), the first
        // tab still takes focus so the list stays reachable by keyboard.
        const focusable = selected || (index === 0 && !options.some(o => o.value === value))
        const classes = [tabClassName, option.className, selected ? 'is-active' : '']
          .filter(Boolean)
          .join(' ')

        return (
          <button
            key={option.value}
            type="button"
            role="tab"
            aria-selected={selected}
            tabIndex={focusable ? 0 : -1}
            onKeyDown={event => {
              const forward = orientation === 'vertical' ? 'ArrowDown' : 'ArrowRight'
              const backward = orientation === 'vertical' ? 'ArrowUp' : 'ArrowLeft'
              if (![forward, backward, 'Home', 'End'].includes(event.key)) return
              event.preventDefault()
              const index = options.indexOf(option)
              const next = event.key === 'Home' ? 0 : event.key === 'End' ? options.length - 1
                : (index + (event.key === forward ? 1 : -1) + options.length) % options.length
              onChange(options[next].value)
              const buttons = event.currentTarget.parentElement?.querySelectorAll<HTMLButtonElement>('[role="tab"]')
              buttons?.[next]?.focus()
            }}
            aria-label={option.ariaLabel}
            title={option.title}
            className={classes}
            onClick={() => { if (!selected) onChange(option.value) }}
          >
            {option.content}
          </button>
        )
      })}
    </div>
  )
}
