<script setup lang="ts">
import { useRouter } from 'vue-router'
import { isNetworkLoading } from './api/client'
import { useAuthStore } from './stores/auth'

const auth = useAuthStore()
const router = useRouter()

async function handleLogout() {
  await auth.logout()
  await router.push({ name: 'login' })
}
</script>

<template>
  <div class="app-shell">
    <div v-if="isNetworkLoading" class="top-progress" aria-label="Memuat data"></div>

    <header v-if="auth.isAuthenticated && !auth.needsMfa" class="topbar">
      <RouterLink to="/" class="topbar-brand">Meja Tamu</RouterLink>
      <nav class="topbar-nav">
        <RouterLink to="/">Beranda</RouterLink>
        <RouterLink to="/events">Event &amp; Tamu</RouterLink>
        <RouterLink v-if="auth.isSuperAdmin" to="/venues">Venue &amp; Ruangan</RouterLink>
        <RouterLink v-if="auth.isSuperAdmin" to="/users">Kelola Akun</RouterLink>
        <button type="button" class="btn btn-ghost-light btn-sm" @click="handleLogout">
          Keluar
        </button>
      </nav>
    </header>

    <main :class="auth.isAuthenticated && !auth.needsMfa ? 'container' : ''">
      <RouterView v-slot="{ Component }">
        <Transition name="page" mode="out-in">
          <component :is="Component" />
        </Transition>
      </RouterView>
    </main>
  </div>
</template>
