<script setup lang="ts">
defineProps<{
  eventId: string
}>()
</script>

<template>
  <nav class="subnav" aria-label="Navigasi Event">
    <RouterLink :to="`/events/${eventId}/guests`">Tamu &amp; Import</RouterLink>
    <RouterLink :to="`/events/${eventId}/seating`">Denah &amp; Kursi</RouterLink>
    <RouterLink :to="`/events/${eventId}/invitations`">Desain Undangan &amp; QR</RouterLink>
    <RouterLink :to="`/events/${eventId}/check-in`">Check-in</RouterLink>
  </nav>
</template>
