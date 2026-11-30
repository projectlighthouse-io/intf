<script setup lang="ts">
/** No personal teams: a new account makes its first team here. */
import { useForm } from '@inertiajs/vue3'
import AuthLayout from '../../layouts/AuthLayout.vue'
import Button from '../../components/Button.vue'
import TextField from '../../components/TextField.vue'


const form = useForm({ name: '' })
</script>

<template>
  <AuthLayout title="Create a team">
    <h2>Create a team</h2>
    <p class="sub">Pools and machines belong to a team. You can invite people to it later.</p>
    <form @submit.prevent="form.post('/teams')">
      <TextField v-model="form.name" label="Team name" placeholder="Sam’s lab" autocomplete="organization" :error="form.errors.name" />
      <Button type="submit" size="xl" block :loading="form.processing">Create team</Button>
    </form>
  </AuthLayout>
</template>
