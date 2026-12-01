<script setup lang="ts">
/**
 * Pool settings: name, hub, mesh options, key rotation and delete.
 * `open: 'rotate'` renders the rotate dialog for /pools/{uuid}/settings/rotate-keys.
 */
import { router, useForm } from '@inertiajs/vue3'
import { computed, ref } from 'vue'
import SettingsLayout from '../../layouts/SettingsLayout.vue'
import Button from '../../components/Button.vue'
import DeletePoolDialog from '../../components/DeletePoolDialog.vue'
import RotateKeysDialog from '../../components/RotateKeysDialog.vue'
import SettingField from '../../components/SettingField.vue'

interface HubCandidate {
  uuid: string
  name: string
  public_ip: string | null
  behind_nat: boolean
  online: boolean
}

const props = defineProps<{
  pool: {
    uuid: string
    name: string
    description: string
    mesh_cidr: string
    listen_port: number
    keepalive_s: number
    hub_uuid: string | null
    keys_rotated_at: string | null
    log_retention_days: number
  }
  machines: HubCandidate[]
  open: 'rotate' | null
}>()

const base = computed(() => `/pools/${props.pool.uuid}`)
const dialog = ref<'rotate' | 'delete' | null>(props.open)

const form = useForm({
  name: props.pool.name,
  description: props.pool.description,
  listen_port: String(props.pool.listen_port),
  keepalive_s: String(props.pool.keepalive_s),
  hub_uuid: props.pool.hub_uuid,
  log_retention_days: String(props.pool.log_retention_days),
})

/** A hub needs a public address the others can reach. */
const canBeHub = (m: HubCandidate) => !!m.public_ip && !m.behind_nat
const offline = computed(() => props.machines.filter((m) => !m.online).length)

function save() {
  form.patch(`${base.value}/settings`, { preserveScroll: true })
}

function close() {
  dialog.value = null
  if (props.open) router.replace({ url: `${base.value}/settings`, preserveState: true, preserveScroll: true })
}
</script>

<template>
  <SettingsLayout :title="`Settings · ${pool.name}`" :pool="pool.uuid" page="general">
    <form id="pool-settings" class="stack" @submit.prevent="save">
      <section class="card">
        <div class="card-head">
          <h1>Pool</h1>
          <p class="muted small">Name and description shown across the panel.</p>
        </div>
        <div class="grid two">
          <SettingField v-model="form.name" label="Name" help="Lower case, used in hostnames." mono :error="form.errors.name" />
          <SettingField v-model="form.description" label="Description" help="Optional." :error="form.errors.description" />
        </div>
      </section>

      <section class="card">
        <div class="card-head">
          <h2>Mesh network</h2>
          <p class="muted small">How machines in this pool reach each other over WireGuard.</p>
        </div>
        <div class="block">
          <div class="strong">Hub</div>
          <p class="muted small hint">Home machines connect out to the hub. It needs a public IP and UDP open.</p>
          <div role="radiogroup" aria-label="Hub machine" class="options">
            <label
              v-for="m in machines"
              :key="m.uuid"
              class="option"
              :class="{ selected: form.hub_uuid === m.uuid, disabled: !canBeHub(m) }"
            >
              <input v-model="form.hub_uuid" type="radio" name="hub" :value="m.uuid" :disabled="!canBeHub(m)" />
              <span class="option-name">
                <span class="strong">{{ m.name }}</span>
                <template v-if="canBeHub(m)">{{ ' ' }}<span class="mono addr muted">{{ m.public_ip }}</span></template>
              </span>
              <span class="mono tag" :class="{ ok: canBeHub(m) }">
                {{ canBeHub(m) ? 'Recommended · public IP' : 'behind NAT' }}
              </span>
            </label>
          </div>
        </div>
        <div class="block grid three">
          <SettingField :model-value="pool.mesh_cidr" label="Address range" help="Locked while machines are joined." mono readonly />
          <SettingField v-model="form.listen_port" label="Port" help="UDP on the hub." mono inputmode="numeric" :error="form.errors.listen_port" />
          <SettingField
            v-model="form.keepalive_s"
            label="Keepalive"
            help="Keeps home NAT open."
            mono
            inputmode="numeric"
            suffix="seconds"
            :error="form.errors.keepalive_s"
          />
        </div>
        <div class="block grid three">
          <SettingField
            v-model="form.log_retention_days"
            label="Keep logs for"
            help="Older lines are deleted."
            mono
            inputmode="numeric"
            suffix="days"
            :error="form.errors.log_retention_days"
          />
        </div>
        <div class="row-action">
          <div>
            <div class="strong">Rotate mesh keys</div>
            <p class="muted small flat">
              Every machine makes new keys. Links drop for about 2 seconds.
              <template v-if="pool.keys_rotated_at">
                Last rotated <span class="mono addr">{{ pool.keys_rotated_at.slice(0, 10) }}</span>.
              </template>
            </p>
          </div>
          <Button variant="secondary" :href="`${base}/settings/rotate-keys`" in-place @click="dialog = 'rotate'">Rotate keys</Button>
        </div>
      </section>
    </form>

    <div class="save">
      <Button variant="ghost" @click="form.reset()">Discard</Button>
      <Button type="submit" form="pool-settings" :loading="form.processing">Save changes</Button>
    </div>

    <section class="danger-zone">
      <div>
        <div class="strong">Delete pool</div>
        <p class="muted small flat">
          <template v-if="machines.length">Removes all {{ machines.length }} machines from the mesh first. </template>You’ll type the pool name to
          confirm.
        </p>
      </div>
      <Button variant="secondary" danger @click="dialog = 'delete'">Delete {{ pool.name }}…</Button>
    </section>

    <template #overlay>
      <RotateKeysDialog
        v-if="dialog === 'rotate'"
        :machines="machines.length"
        :offline="offline"
        :action="`${base}/rotate-keys`"
        :cancel-href="`${base}/settings`"
        @close="close"
      />
      <DeletePoolDialog
        v-if="dialog === 'delete'"
        :name="pool.name"
        :machines="machines.length"
        :action="base"
        :cancel-href="`${base}/settings`"
        @close="close"
      />
    </template>
  </SettingsLayout>
</template>

<style scoped>
.stack {
  display: flex;
  flex-direction: column;
  gap: 24px;
}

.card {
  background: var(--white);
  border: 1px solid var(--line);
  border-radius: var(--radius-lg);
  overflow: hidden;
}

.card-head {
  padding: 20px 24px;
  border-bottom: 1px solid var(--line);
}

h1,
h2 {
  margin: 0;
  font-size: 18px;
  font-weight: 500;
  letter-spacing: -0.02em;
}

.card-head p {
  margin: 2px 0 0;
}

.small {
  font-size: 13px;
}

.strong {
  font-weight: 500;
}

.flat {
  margin: 2px 0 0;
}

.grid {
  padding: 24px;
  display: grid;
  gap: 16px;
}

.grid.two {
  grid-template-columns: repeat(auto-fit, minmax(220px, 1fr));
}

.grid.three {
  grid-template-columns: repeat(auto-fit, minmax(180px, 1fr));
}

.block {
  padding: 24px;
  border-bottom: 1px solid var(--line);
}

.hint {
  margin: 2px 0 12px;
}

.options {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.option {
  display: flex;
  gap: 12px;
  align-items: center;
  padding: 12px 14px;
  border: 1px solid var(--line);
  border-radius: var(--radius);
  cursor: pointer;
  flex-wrap: wrap;
}

.option:hover:not(.disabled) {
  background: var(--tint);
}

.option.selected {
  border: 1.5px solid var(--accent);
  box-shadow: 0 0 0 4px var(--accent-soft);
}

.option.disabled {
  color: var(--faint);
  cursor: default;
}

.option input {
  margin: 0;
  accent-color: var(--ink);
}

.option-name {
  flex: 1;
  min-width: 160px;
}

.addr {
  font-size: 12px;
}

.tag {
  font-size: 11px;
  padding: 1px 6px;
  border-radius: 999px;
  border: 1px solid var(--line);
}

.tag.ok {
  border-color: var(--accent-line);
  color: var(--accent-text);
}

.row-action,
.danger-zone {
  padding: 20px 24px;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 16px;
  flex-wrap: wrap;
}

.save {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
}

.danger-zone {
  border: 1px solid #fecdca;
  border-radius: var(--radius-lg);
  background: var(--white);
}
</style>
