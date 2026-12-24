import { createApp } from 'vue'
import App from './App.vue'
import { router } from './router'
import './styles/main.css'

const root = document.getElementById('app')!
createApp(App, { wait: Number(root.dataset.wait) || 0 })
  .use(router)
  .mount(root)
