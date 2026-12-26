import tailwind from '@tailwindcss/postcss'
import splitIs from './postcss-split-is.js'

export default {
  plugins: [tailwind(), splitIs()],
}
