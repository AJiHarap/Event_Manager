import { createRouter, createWebHistory } from 'vue-router'
import { useAuthStore } from '../stores/auth'
import LoginView from '../views/LoginView.vue'
import TotpView from '../views/TotpView.vue'
import DashboardView from '../views/DashboardView.vue'
import UsersAdminView from '../views/UsersAdminView.vue'
import EventSelectView from '../views/EventSelectView.vue'
import GuestsView from '../views/GuestsView.vue'
import VenuesView from '../views/VenuesView.vue'
import SeatingView from '../views/SeatingView.vue'
import InvitationsView from '../views/InvitationsView.vue'
import CheckInView from '../views/CheckInView.vue'

const router = createRouter({
  history: createWebHistory(),
  routes: [
    { path: '/login', name: 'login', component: LoginView, meta: { public: true } },
    { path: '/2fa', name: 'totp', component: TotpView },
    { path: '/', name: 'dashboard', component: DashboardView },
    { path: '/events', name: 'events', component: EventSelectView },
    { path: '/events/:eventId/guests', name: 'guests', component: GuestsView },
    { path: '/events/:eventId/seating', name: 'seating', component: SeatingView },
    { path: '/events/:eventId/invitations', name: 'invitations', component: InvitationsView },
    { path: '/events/:eventId/check-in', name: 'check-in', component: CheckInView },
    { path: '/venues', name: 'venues', component: VenuesView, meta: { superAdminOnly: true } },
    { path: '/users', name: 'users', component: UsersAdminView, meta: { superAdminOnly: true } },
  ],
})

router.beforeEach(async (to) => {
  const auth = useAuthStore()
  if (!auth.initialized) {
    await auth.fetchMe()
  }

  if (to.meta.public) {
    if (auth.isAuthenticated) {
      return auth.needsMfa ? { name: 'totp' } : { name: 'dashboard' }
    }
    return true
  }

  if (!auth.isAuthenticated) {
    return { name: 'login' }
  }

  if (auth.needsMfa && to.name !== 'totp') {
    return { name: 'totp' }
  }

  if (!auth.needsMfa && to.name === 'totp') {
    return { name: 'dashboard' }
  }

  if (to.meta.superAdminOnly && !auth.isSuperAdmin) {
    return { name: 'dashboard' }
  }

  return true
})

export default router
