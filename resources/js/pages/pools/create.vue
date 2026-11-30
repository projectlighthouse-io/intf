<script setup lang="ts">
/** A new pool in the current team: a name and, optionally, its network. */
import { Link, useForm } from '@inertiajs/vue3'
import AuthLayout from '../../layouts/AuthLayout.vue'
import Button from '../../components/Button.vue'
import Icon from '../../components/Icon.vue'
import TextField from '../../components/TextField.vue'

const props = defineProps<{ default_cidr: string | null }>()

const form = useForm({ name: '', description: '', mesh_cidr: props.default_cidr ?? '' })
</script>

<template>
  <AuthLayout title="New pool">
    <template #top><Link href="/" class="back"><Icon name="arrowLeft" :size="14" />Back</Link></template>

    <h2>New pool</h2>
    <p class="sub">Machines in a pool share one private network. Its address range can’t change once machines join.</p>
    <form @submit.prevent="form.post('/pools')">
      <TextField v-model="form.name" label="Name" placeholder="home" :error="form.errors.name" />
      <TextField v-model="form.description" label="Description (optional)" :error="form.errors.description" />
      <TextField v-model="form.mesh_cidr" label="Network" placeholder="10.80.1.0/24" :error="form.errors.mesh_cidr" />
      <Button type="submit" size="xl" block :loading="form.processing">Create pool</Button>
    </form>
  </AuthLayout>
</template>
