<script setup lang="ts">
import { ref } from 'vue'
import { useRouter } from 'vue-router'
import { useAuthStore } from '../stores/auth'

const auth = useAuthStore()
const router = useRouter()

const username = ref('')
const password = ref('')
const loading = ref(false)
const error = ref('')

async function onSubmit() {
  error.value = ''
  loading.value = true
  try {
    const me = await auth.login(username.value, password.value)
    if (me.mfa_setup_required || !me.mfa_verified) {
      await router.push({ name: 'totp' })
    } else {
      await router.push({ name: 'dashboard' })
    }
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Gagal masuk'
  } finally {
    loading.value = false
  }
}
</script>

<template>
  <div class="auth-center">
    <div class="card card-narrow">
      <h1>Meja Tamu</h1>
      <p class="subtitle">Sistem undangan &amp; denah tempat duduk event hotel Bengkulu</p>

      <div v-if="error" class="alert alert-error">{{ error }}</div>

      <form @submit.prevent="onSubmit">
        <div class="field">
          <label for="username">Username</label>
          <input
            id="username"
            v-model="username"
            type="text"
            autocomplete="username"
            placeholder="contoh: admin.acara"
            required
          />
        </div>

        <div class="field">
          <label for="password">Kata Sandi</label>
          <input
            id="password"
            v-model="password"
            type="password"
            autocomplete="current-password"
            required
          />
        </div>

        <button type="submit" class="btn btn-full" :disabled="loading">
          <span v-if="loading" class="spinner spinner-sm spinner-light"></span>
          <span>{{ loading ? 'Memeriksa...' : 'Masuk' }}</span>
        </button>
      </form>

      <p style="font-size: 0.82rem; color: var(--muted); margin-top: 1.25rem; margin-bottom: 0;">
        Tidak ada pendaftaran publik. Hubungi Super Admin untuk mendapatkan akun.
      </p>
    </div>
  </div>
</template>
