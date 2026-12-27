/* Vulkan: clears and presents 60 frames in a window, and reads the last one back. */
#define VK_USE_PLATFORM_WIN32_KHR
#define VK_NO_PROTOTYPES
#include "window.h"
#include <vulkan/vulkan.h>
#define VK(what, call) do { VkResult r_ = (call); if (r_ < 0) { printf("%s failed %d\n", what, r_); return 1; } } while (0)
#define I(name) PFN_##name name = (PFN_##name)get(inst, #name)
#define D(name) PFN_##name name = (PFN_##name)vkGetDeviceProcAddr(dev, #name)
int main(void)
{
    HMODULE m = LoadLibraryA("vulkan-1.dll"); PFN_vkGetInstanceProcAddr get = m ? (void *)GetProcAddress(m, "vkGetInstanceProcAddr") : NULL; VkInstance inst = 0;
    if (!get) { printf("no vulkan-1.dll %lu\n", GetLastError()); return 1; }
    HWND h = make_window(); I(vkCreateInstance);
    const char *ie[] = {VK_KHR_SURFACE_EXTENSION_NAME, VK_KHR_WIN32_SURFACE_EXTENSION_NAME}, *de[] = {VK_KHR_SWAPCHAIN_EXTENSION_NAME};
    VkApplicationInfo app = {VK_STRUCTURE_TYPE_APPLICATION_INFO, .apiVersion = VK_API_VERSION_1_2};
    VkInstanceCreateInfo ii = {VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO, .pApplicationInfo = &app, .enabledExtensionCount = 2, .ppEnabledExtensionNames = ie};
    VK("instance", vkCreateInstance(&ii, 0, &inst));
    I(vkEnumeratePhysicalDevices); I(vkGetPhysicalDeviceProperties); I(vkGetPhysicalDeviceMemoryProperties); I(vkCreateDevice); I(vkGetDeviceProcAddr); I(vkCreateWin32SurfaceKHR); I(vkGetPhysicalDeviceSurfaceSupportKHR); I(vkGetPhysicalDeviceSurfaceCapabilitiesKHR); I(vkGetPhysicalDeviceSurfaceFormatsKHR);
    uint32_t n = 1; VkPhysicalDevice gpu; VK("devices", vkEnumeratePhysicalDevices(inst, &n, &gpu)); VkPhysicalDeviceProperties pp; vkGetPhysicalDeviceProperties(gpu, &pp);
    printf("Vulkan %u.%u on '%s'\n", VK_API_VERSION_MAJOR(pp.apiVersion), VK_API_VERSION_MINOR(pp.apiVersion), pp.deviceName);
    VkSurfaceKHR surf; VkWin32SurfaceCreateInfoKHR wi = {VK_STRUCTURE_TYPE_WIN32_SURFACE_CREATE_INFO_KHR, .hinstance = GetModuleHandleW(0), .hwnd = h}; VK("surface", vkCreateWin32SurfaceKHR(inst, &wi, 0, &surf));
    VkBool32 can = 0; vkGetPhysicalDeviceSurfaceSupportKHR(gpu, 0, surf, &can); if (!can) { printf("queue family 0 cannot present\n"); return 1; }
    float one = 1; VkDeviceQueueCreateInfo qi = {VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO, .queueCount = 1, .pQueuePriorities = &one}; VkDevice dev;
    VkDeviceCreateInfo di = {VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO, .queueCreateInfoCount = 1, .pQueueCreateInfos = &qi, .enabledExtensionCount = 1, .ppEnabledExtensionNames = de}; VK("device", vkCreateDevice(gpu, &di, 0, &dev));
    D(vkGetDeviceQueue); D(vkCreateSwapchainKHR); D(vkGetSwapchainImagesKHR); D(vkAcquireNextImageKHR); D(vkQueuePresentKHR); D(vkCreateCommandPool); D(vkAllocateCommandBuffers); D(vkBeginCommandBuffer); D(vkEndCommandBuffer); D(vkCmdPipelineBarrier); D(vkCmdClearColorImage); D(vkCmdCopyImageToBuffer); D(vkQueueSubmit); D(vkQueueWaitIdle); D(vkCreateSemaphore); D(vkCreateFence); D(vkWaitForFences); D(vkResetFences); D(vkCreateBuffer); D(vkGetBufferMemoryRequirements); D(vkAllocateMemory); D(vkBindBufferMemory); D(vkMapMemory);
    VkQueue q; vkGetDeviceQueue(dev, 0, 0, &q); VkSurfaceCapabilitiesKHR cap; VK("capabilities", vkGetPhysicalDeviceSurfaceCapabilitiesKHR(gpu, surf, &cap));
    VkSurfaceFormatKHR fm[32]; n = 32; VK("formats", vkGetPhysicalDeviceSurfaceFormatsKHR(gpu, surf, &n, fm)); VkSurfaceFormatKHR f = fm[0]; for (uint32_t i = 0; i < n; i++) if (fm[i].format == VK_FORMAT_B8G8R8A8_UNORM) f = fm[i];
    VkSwapchainCreateInfoKHR si = {VK_STRUCTURE_TYPE_SWAPCHAIN_CREATE_INFO_KHR, .surface = surf, .minImageCount = cap.minImageCount < 2 ? 2 : cap.minImageCount, .imageFormat = f.format, .imageColorSpace = f.colorSpace, .imageExtent = cap.currentExtent, .imageArrayLayers = 1, .imageUsage = VK_IMAGE_USAGE_TRANSFER_DST_BIT | VK_IMAGE_USAGE_TRANSFER_SRC_BIT, .preTransform = cap.currentTransform, .compositeAlpha = VK_COMPOSITE_ALPHA_OPAQUE_BIT_KHR, .presentMode = VK_PRESENT_MODE_FIFO_KHR, .clipped = VK_TRUE};
    VkSwapchainKHR sc; VK("swap chain", vkCreateSwapchainKHR(dev, &si, 0, &sc)); VkImage im[8]; n = 8; VK("images", vkGetSwapchainImagesKHR(dev, sc, &n, im));
    VkCommandPoolCreateInfo ci = {VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO, .flags = VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT}; VkCommandPool pool; VK("pool", vkCreateCommandPool(dev, &ci, 0, &pool));
    VkCommandBufferAllocateInfo ai = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO, .commandPool = pool, .commandBufferCount = 1}; VkCommandBuffer cb; VK("commands", vkAllocateCommandBuffers(dev, &ai, &cb));
    VkFenceCreateInfo fi = {VK_STRUCTURE_TYPE_FENCE_CREATE_INFO}; VkFence fence; VK("fence", vkCreateFence(dev, &fi, 0, &fence)); VkSemaphoreCreateInfo sei = {VK_STRUCTURE_TYPE_SEMAPHORE_CREATE_INFO}; VkSemaphore done[8]; for (uint32_t i = 0; i < n; i++) VK("semaphore", vkCreateSemaphore(dev, &sei, 0, &done[i]));
    VkBufferCreateInfo bi = {VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO, .size = 4, .usage = VK_BUFFER_USAGE_TRANSFER_DST_BIT}; VkBuffer buf; VK("buffer", vkCreateBuffer(dev, &bi, 0, &buf)); VkMemoryRequirements mr; vkGetBufferMemoryRequirements(dev, buf, &mr);
    VkPhysicalDeviceMemoryProperties mp; vkGetPhysicalDeviceMemoryProperties(gpu, &mp); uint32_t t = 0; while (t < mp.memoryTypeCount && !((mr.memoryTypeBits >> t & 1) && (mp.memoryTypes[t].propertyFlags & 6) == 6)) t++;
    VkMemoryAllocateInfo mi = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .allocationSize = mr.size, .memoryTypeIndex = t}; VkDeviceMemory mem; VK("memory", vkAllocateMemory(dev, &mi, 0, &mem)); VK("bind", vkBindBufferMemory(dev, buf, mem, 0)); uint8_t *px; VK("map", vkMapMemory(dev, mem, 0, 4, 0, (void **)&px));
    int ok = 0; VkImageSubresourceRange all = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1}; VkClearColorValue col = {{0.2f, 1, 0, 1}};
    for (int i = 0; i < FRAMES; i++) {
        uint32_t k; VK("acquire", vkAcquireNextImageKHR(dev, sc, UINT64_MAX, 0, fence, &k)); vkWaitForFences(dev, 1, &fence, 1, UINT64_MAX); vkResetFences(dev, 1, &fence);
        VkCommandBufferBeginInfo bg = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO}; VK("begin", vkBeginCommandBuffer(cb, &bg));
        VkImageMemoryBarrier b = {VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER, .dstAccessMask = VK_ACCESS_TRANSFER_WRITE_BIT, .newLayout = VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, .srcQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .dstQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .image = im[k], .subresourceRange = all};
        vkCmdPipelineBarrier(cb, 0x1000, 0x1000, 0, 0, 0, 0, 0, 1, &b); vkCmdClearColorImage(cb, im[k], b.newLayout, &col, 1, &all);
        b.srcAccessMask = VK_ACCESS_TRANSFER_WRITE_BIT; b.dstAccessMask = VK_ACCESS_TRANSFER_READ_BIT; b.oldLayout = b.newLayout; b.newLayout = VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL; vkCmdPipelineBarrier(cb, 0x1000, 0x1000, 0, 0, 0, 0, 0, 1, &b);
        VkBufferImageCopy cp = {.imageSubresource = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 0, 1}, .imageOffset = {5, 5, 0}, .imageExtent = {1, 1, 1}}; vkCmdCopyImageToBuffer(cb, im[k], b.newLayout, buf, 1, &cp);
        b.srcAccessMask = VK_ACCESS_TRANSFER_READ_BIT; b.dstAccessMask = 0; b.oldLayout = b.newLayout; b.newLayout = VK_IMAGE_LAYOUT_PRESENT_SRC_KHR; vkCmdPipelineBarrier(cb, 0x1000, 0x2000, 0, 0, 0, 0, 0, 1, &b);
        VK("end", vkEndCommandBuffer(cb)); VkSubmitInfo su = {VK_STRUCTURE_TYPE_SUBMIT_INFO, .commandBufferCount = 1, .pCommandBuffers = &cb, .signalSemaphoreCount = 1, .pSignalSemaphores = &done[k]}; VK("submit", vkQueueSubmit(q, 1, &su, 0));
        VkPresentInfoKHR pr = {VK_STRUCTURE_TYPE_PRESENT_INFO_KHR, .waitSemaphoreCount = 1, .pWaitSemaphores = &done[k], .swapchainCount = 1, .pSwapchains = &sc, .pImageIndices = &k}; ok += vkQueuePresentKHR(q, &pr) >= 0; vkQueueWaitIdle(q); pump();
    }
    int bgr = f.format == VK_FORMAT_B8G8R8A8_UNORM; return verdict("vulkan", ok, px[bgr ? 2 : 0], px[1], px[bgr ? 0 : 2]);
}
