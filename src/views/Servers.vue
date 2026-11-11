<template>
  <div class="flex h-full flex-col gap-3">
    <!-- 顶部操作栏（独立磨砂卡片） -->
    <div class="glass-panel glass-panel-flat flex shrink-0 items-center justify-between gap-3 px-5 py-3">
      <h2 class="text-lg font-semibold">{{ t("menu.servers") }}</h2>
      <a-space>
        <a-button :loading="loading" :icon="h(ReloadOutlined)" @click="refresh()">
          {{ t("server.refresh") }}
        </a-button>
        <a-button data-tour="server-create" type="primary" :icon="h(PlusOutlined)" @click="openCreate">
          {{ t("server.add") }}
        </a-button>
      </a-space>
    </div>

    <!-- 内容区（独立磨砂卡片，内部滚动） -->
    <div class="glass-panel glass-panel-flat min-h-0 flex-1 overflow-y-auto p-5">
      <a-spin :spinning="loading">
        <a-empty v-if="!servers.length" class="mt-20" :description="t('server.empty')" />

        <div v-else class="grid grid-cols-1 gap-4 md:grid-cols-2 xl:grid-cols-3">
          <ServerCard v-for="item in servers" :key="item.id" :server="item" @edit="openEdit(item)"
            :testing="serverTest.testingIds.has(item.id)" @test="onTest(item)"
            @delete="onDelete(item)" @toggle-enabled="(value) => onToggleEnabled(item, value)"
            @toggle-pinned="(value) => onTogglePinned(item, value)" />
        </div>
      </a-spin>
    </div>

    <!-- 新增 / 编辑弹窗 -->
    <ServerFormModal v-model:open="modalOpen" :server="editing" @saved="onSaved" />
  </div>
</template>

<script setup lang="ts">
import { h } from "vue"
import { PlusOutlined, ReloadOutlined } from "@ant-design/icons-vue"
import { message, notification } from "ant-design-vue"
import { useI18n } from "vue-i18n"
import { deleteServer, getServerList, setServerEnabled, setServerPinned } from "@/api/server"
import ServerCard from "@/components/server/ServerCard.vue"
import ServerFormModal from "@/components/server/ServerFormModal.vue"
import type { Server } from "@/types/server"
import { isTauri } from "@/utils/window"
import { useServerTestStore } from "@/stores/serverTest"

const { t } = useI18n()
const serverTest = useServerTestStore()

const servers = ref<Server[]>([])
const loading = ref(false)
const modalOpen = ref(false)
const editing = ref<Server | null>(null)

function errMsg(e: unknown) {
  return e instanceof Error ? e.message : String(e)
}

async function onTest(server: Server) {
  if (!isTauri() || serverTest.testingIds.has(server.id)) return
  try {
    const result = await serverTest.test(server.id)
    if (!result) return
    const type = result.auth === "passed" ? "success"
      : result.auth === "rejected" || result.connection === "unreachable" ? "error" : "warning"
    notification[type]({
      message: t("server.testResult.title", { name: server.name }),
      description: h("div", { class: "space-y-1" }, [
        h("p", t(`server.testResult.reasons.${result.reason}`)),
        h("p", t(`server.testResult.connection.${result.connection}`)),
        ...(result.tcp_probe === "skipped" ? [] : [h("p", t(`server.testResult.tcp.${result.tcp_probe}`))]),
        h("p", t(`server.testResult.auth.${result.auth}`)),
        h("p", { class: "text-xs opacity-60" }, t("server.testResult.meta", {
          version: result.client_version ?? t("server.testResult.noClient"),
          seconds: (result.duration_ms / 1000).toFixed(1),
        })),
      ]),
      duration: result.reason === "ok" ? 5 : 10,
    })
  } catch (error) {
    notification.error({ message: t("server.testResult.title", { name: server.name }), description: errMsg(error) })
  }
}

/** 拉取服务器列表，silent 为 true 时静默刷新（不显示 loading） */
async function refresh(silent = false) {
  if (!isTauri()) return
  if (!silent) loading.value = true
  try {
    servers.value = (await getServerList()) ?? []
  } catch (e) {
    message.error(errMsg(e))
  } finally {
    if (!silent) loading.value = false
  }
}

function openCreate() {
  editing.value = null
  modalOpen.value = true
}

function openEdit(server: Server) {
  editing.value = server
  modalOpen.value = true
}

function onSaved() {
  refresh(true)
}

async function onDelete(server: Server) {
  try {
    await deleteServer(server.id)
    message.success(t("server.deleteSuccess"))
    refresh(true)
  } catch (e) {
    message.error(errMsg(e))
  }
}

async function onTogglePinned(server: Server, value: boolean) {
  try {
    await setServerPinned(server.id, value)
    server.pinned = value
    refresh(true)
  } catch (e) {
    message.error(errMsg(e))
    refresh(true)
  }
}

async function onToggleEnabled(server: Server, value: boolean) {
  try {
    await setServerEnabled(server.id, value)
    // 启用互斥：本地同步其它服务器状态
    servers.value.forEach((item) => {
      item.enabled = item.id === server.id ? value : false
    })
    refresh(true)
  } catch (e) {
    message.error(errMsg(e))
    refresh(true)
  }
}

onMounted(() => refresh())
</script>
