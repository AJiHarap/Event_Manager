import { defineStore } from 'pinia'
import { computed, ref } from 'vue'
import { apiFetch, ApiError, type MeResponse, setCsrfToken } from '../api/client'

export const useAuthStore = defineStore('auth', () => {
  const user = ref<MeResponse | null>(null)
  const initialized = ref(false)

  const isAuthenticated = computed(() => user.value !== null)
  const isSuperAdmin = computed(() => user.value?.role === 'super_admin' && user.value.mfa_verified)
  const needsMfa = computed(
    () => user.value !== null && (user.value.mfa_setup_required || !user.value.mfa_verified),
  )

  function applyMe(me: MeResponse) {
    user.value = me
    setCsrfToken(me.csrf_token)
  }

  async function fetchMe() {
    try {
      const me = await apiFetch<MeResponse>('/auth/me')
      applyMe(me)
    } catch (err) {
      if (err instanceof ApiError && err.status === 401) {
        user.value = null
        setCsrfToken('')
      }
    } finally {
      initialized.value = true
    }
  }

  async function login(username: string, password: string) {
    const me = await apiFetch<MeResponse>('/auth/login', {
      method: 'POST',
      body: JSON.stringify({ username, password }),
    })
    applyMe(me)
    return me
  }

  async function logout() {
    try {
      await apiFetch('/auth/logout', { method: 'POST' })
    } finally {
      user.value = null
      setCsrfToken('')
    }
  }

  return {
    user,
    initialized,
    isAuthenticated,
    isSuperAdmin,
    needsMfa,
    applyMe,
    fetchMe,
    login,
    logout,
  }
})
