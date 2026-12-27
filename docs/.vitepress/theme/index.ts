import DefaultTheme from 'vitepress/theme'
import type { Theme } from 'vitepress'
import TryCarve from './TryCarve.vue'
import SyntaxSearch from './SyntaxSearch.vue'
import './custom.css'

export default {
  extends: DefaultTheme,
  enhanceApp({ app }) {
    app.component('TryCarve', TryCarve)
    app.component('SyntaxSearch', SyntaxSearch)
  },
} satisfies Theme
