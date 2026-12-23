/** @type {import('tailwindcss').Config} */
export default {
  content: ['./index.html', './src/**/*.{ts,tsx}'],
  theme: {
    extend: {
      colors: {
        // Theme tokens, so utility classes follow light/dark like the CSS does.
        alabaster: 'var(--bg-alabaster)',
        obsidian: 'var(--fg-obsidian)',
        slate: 'var(--fg-slate)',
      },
      fontFamily: {
        mono: ['JetBrains Mono', 'monospace'],
        sans: ['var(--font-body)'],
      },
      borderRadius: {
        DEFAULT: '0px',
        sm: '0px',
        md: '0px',
        lg: '0px',
        xl: '0px',
        full: '0px',
      },
    },
  },
  plugins: [],
}
