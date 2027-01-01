<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { useRouter } from 'vue-router'
import { apiFetch, type MeResponse, type TotpSetupResponse } from '../api/client'
import { useAuthStore } from '../stores/auth'

const auth = useAuthStore()
const router = useRouter()

const code = ref('')
const setup = ref<TotpSetupResponse | null>(null)
const loading = ref(false)
const error = ref('')

const isSetupMode = () => Boolean(auth.user?.mfa_setup_required)

async function loadSetup() {
  if (!isSetupMode()) return
  loading.value = true
  error.value = ''
  try {
    setup.value = await apiFetch<TotpSetupResponse>('/auth/totp/setup', { method: 'POST' })
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Gagal membuat kode 2FA'
  } finally {
    loading.value = false
  }
}

async function onSubmit() {
  error.value = ''
  loading.value = true
  try {
    const endpoint = isSetupMode() ? '/auth/totp/confirm' : '/auth/totp/verify'
    const me = await apiFetch<MeResponse>(endpoint, {
      method: 'POST',
      body: JSON.stringify({ code: code.value.trim() }),
    })
    auth.applyMe(me)
    await router.push({ name: 'dashboard' })
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Kode 2FA tidak valid'
  } finally {
    loading.value = false
  }
}

async function onLogout() {
  await auth.logout()
  await router.push({ name: 'login' })
}

onMounted(loadSetup)
</script>

<template>
  <div class="auth-center">
    <div class="card card-narrow">
      <h1>{{ isSetupMode() ? 'Aktifkan 2FA' : 'Verifikasi 2FA' }}</h1>
      <p class="subtitle">
        {{
          isSetupMode()
            ? 'Akun admin wajib mengaktifkan autentikasi dua faktor (Google Authenticator / Authy).'
            : 'Masukkan 6 digit kode dari aplikasi autentikator Anda.'
        }}
      </p>

      <div v-if="error" class="alert alert-error">{{ error }}</div>

      <template v-if="isSetupMode() && setup">
        <!-- SVG dihasilkan langsung oleh backend dari secret TOTP pengguna -->
        <div class="qr-box" v-html="setup.qr_svg" />
        <p style="font-size: 0.84rem; color: var(--muted); margin-top: 0;">
          Atau masukkan kunci manual berikut:
        </p>
        <p class="mono" style="background: #f8fafc; padding: 0.5rem; border-radius: 6px; border: 1px solid var(--border);">
          {{ setup.manual_secret }}
        </p>
      </template>

      <form @submit.prevent="onSubmit">
        <div class="field">
          <label for="totp-code">Kode 6 Digit</label>
          <input
            id="totp-code"
            v-model="code"
            type="text"
            inputmode="numeric"
            autocomplete="one-time-code"
            maxlength="6"
            placeholder="000000"
            required
          />
        </div>

        <button type="submit" class="btn btn-full" :disabled="loading">
          {{ loading ? 'Memverifikasi...' : isSetupMode() ? 'Aktifkan & Masuk' : 'Verifikasi' }}
        </button>
      </form>

      <button
        type="button"
        class="btn btn-secondary btn-full"
        style="margin-top: 0.75rem;"
        @click="onLogout"
      >
        Batalkan &amp; Keluar
      </button>
    </div>
  </div>
</template>
