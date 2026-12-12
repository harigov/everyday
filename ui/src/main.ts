import './styles/app.css'
import { mount } from 'svelte'
import App from './App.svelte'
import AppLockCover from './components/AppLockCover.svelte'
import { mobileShell } from './lib/api'
import { appLock, guardKeys } from './lib/applock.svelte'
import { installLongPress, isIOS } from './lib/longpress'

// "ResizeObserver loop completed with undelivered notifications": a list that
// measures its rows as they are drawn (virtua, behind `VirtualList`) changes
// size in the same frame it is measured in, the browser puts off telling it
// until the next, and WebKit reports that deferral as an uncaught error.
// Nothing is lost -- the next frame delivers it -- so it is not let through
// as one.
window.addEventListener('error', (e) => {
  if (e.message?.includes('ResizeObserver loop')) {
    e.preventDefault()
    e.stopImmediatePropagation()
  }
})

// iOS raises no `contextmenu` for a long press, which is how a phone opens
// every row's menu. See `lib/longpress.ts`.
if (isIOS()) installLongPress()

const target = document.getElementById('app')
if (!target) throw new Error('#app is missing from index.html')

// The phone's app lock: its cover is drawn first, into an element of its own
// on <body>, so it is over everything the app draws -- toasts and dialogs are
// appended to <body> too -- and is already up before the app's first frame.
// Its key guard is registered ahead of the app's own listeners, which is what
// lets it stop them. Nothing here exists off a phone.
if (mobileShell) {
  const cover = document.createElement('div')
  cover.id = 'app-lock'
  document.body.append(cover)
  guardKeys(() => cover)
  mount(AppLockCover, { target: cover })
  appLock.start()
}

export default mount(App, { target })
