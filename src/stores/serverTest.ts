import { defineStore } from "pinia"
import { ref } from "vue"
import { testServer } from "@/api/server"
import { useFrpcStore } from "@/stores/frpc"

/** 应用级保留检测状态，切换页面后也不会重复启动同一服务器的检测。 */
export const useServerTestStore = defineStore("serverTest", () => {
  const testingIds = ref(new Set<number>())
  const frpc = useFrpcStore()

  async function test(id: number) {
    if (testingIds.value.has(id)) return
    testingIds.value.add(id)
    try {
      const downloadId = frpc.selectedId ? Number(frpc.selectedId) : undefined
      return await testServer(id, downloadId)
    } finally {
      testingIds.value.delete(id)
    }
  }

  return { testingIds, test }
})
