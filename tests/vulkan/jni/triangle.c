// A NativeActivity that draws with Vulkan: a blue screen with a triangle on it, red, green and blue in its corners and white in the middle,
// through a render pass, a pipeline with SPIR-V shaders, corners in memory that it writes through vkMapMemory, and a swapchain on the window.
// It says in the log what it did, and why not.
#include <android/log.h>
#include <android/native_activity.h>
#include <pthread.h>
#include <string.h>
#include <time.h>
#include <vulkan/vulkan.h>
#include <vulkan/vulkan_android.h>
#include "shaders.h"

#define say(...) __android_log_print(ANDROID_LOG_INFO, "VkTest", __VA_ARGS__)
#define must(x) do { VkResult r_ = (x); if (r_ < 0) { say("%s: %d", #x, r_); return -1; } } while (0)

/// x, y, and the colour of each corner
static const float corners[] = { 0.0f, -0.6f, 1, 0, 0, 0.6f, 0.6f, 0, 1, 0, -0.6f, 0.6f, 0, 0, 1 };
static ANativeWindow *volatile window;
static volatile int over;
static pthread_t thread;

static int draw(ANativeWindow *win) {
    uint32_t version = 0;
    vkEnumerateInstanceVersion(&version);
    say("instance version %u.%u", VK_VERSION_MAJOR(version), VK_VERSION_MINOR(version));
    const char *iext[] = { "VK_KHR_surface", "VK_KHR_android_surface" };
    VkApplicationInfo app = { VK_STRUCTURE_TYPE_APPLICATION_INFO, 0, "triangle", 1, "none", 1, VK_API_VERSION_1_1 };
    VkInstanceCreateInfo ici = { VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO, 0, 0, &app, 0, 0, 2, iext };
    VkInstance inst;
    must(vkCreateInstance(&ici, 0, &inst));
    uint32_t n = 1;
    VkPhysicalDevice phys;
    VkResult r = vkEnumeratePhysicalDevices(inst, &n, &phys);
    if (r < 0 || n == 0) { say("no physical device: %d", r); return -1; }
    VkPhysicalDeviceProperties props;
    vkGetPhysicalDeviceProperties(phys, &props);
    say("device %s, Vulkan %u.%u", props.deviceName, VK_VERSION_MAJOR(props.apiVersion), VK_VERSION_MINOR(props.apiVersion));
    VkAndroidSurfaceCreateInfoKHR sci = { VK_STRUCTURE_TYPE_ANDROID_SURFACE_CREATE_INFO_KHR, 0, 0, win };
    VkSurfaceKHR surf;
    must(vkCreateAndroidSurfaceKHR(inst, &sci, 0, &surf));
    // a family that draws and presents
    VkQueueFamilyProperties fams[16];
    n = 16;
    vkGetPhysicalDeviceQueueFamilyProperties(phys, &n, fams);
    uint32_t fam = 0;
    for (; fam < n; fam++) { VkBool32 ok = 0; vkGetPhysicalDeviceSurfaceSupportKHR(phys, fam, surf, &ok); if (ok && fams[fam].queueFlags & VK_QUEUE_GRAPHICS_BIT) break; }
    if (fam == n) { say("no queue that draws and presents"); return -1; }
    float prio = 1;
    VkDeviceQueueCreateInfo qci = { VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO, 0, 0, fam, 1, &prio };
    const char *dext[] = { "VK_KHR_swapchain" };
    VkDeviceCreateInfo dci = { VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO, 0, 0, 1, &qci, 0, 0, 1, dext, 0 };
    VkDevice dev;
    must(vkCreateDevice(phys, &dci, 0, &dev));
    VkQueue q;
    vkGetDeviceQueue(dev, fam, 0, &q);

    VkSurfaceCapabilitiesKHR caps;
    must(vkGetPhysicalDeviceSurfaceCapabilitiesKHR(phys, surf, &caps));
    VkSurfaceFormatKHR fmts[8];
    n = 8;
    vkGetPhysicalDeviceSurfaceFormatsKHR(phys, surf, &n, fmts);
    VkFormat fmt = fmts[0].format;
    VkExtent2D ext = caps.currentExtent;
    say("window %ux%u, format %d", ext.width, ext.height, fmt);
    VkSwapchainCreateInfoKHR swci = { VK_STRUCTURE_TYPE_SWAPCHAIN_CREATE_INFO_KHR, 0, 0, surf, caps.minImageCount < 3 ? 3 : caps.minImageCount, fmt, fmts[0].colorSpace, ext, 1,
        VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT, VK_SHARING_MODE_EXCLUSIVE, 0, 0, VK_SURFACE_TRANSFORM_IDENTITY_BIT_KHR, VK_COMPOSITE_ALPHA_OPAQUE_BIT_KHR, VK_PRESENT_MODE_FIFO_KHR, 1, 0 };
    VkSwapchainKHR sc;
    must(vkCreateSwapchainKHR(dev, &swci, 0, &sc));
    VkImage imgs[8];
    uint32_t count = 8;
    must(vkGetSwapchainImagesKHR(dev, sc, &count, imgs));

    VkAttachmentDescription att = { 0, fmt, VK_SAMPLE_COUNT_1_BIT, VK_ATTACHMENT_LOAD_OP_CLEAR, VK_ATTACHMENT_STORE_OP_STORE, VK_ATTACHMENT_LOAD_OP_DONT_CARE, VK_ATTACHMENT_STORE_OP_DONT_CARE, VK_IMAGE_LAYOUT_UNDEFINED, VK_IMAGE_LAYOUT_PRESENT_SRC_KHR };
    VkAttachmentReference ref = { 0, VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL };
    VkSubpassDescription sub = { 0, VK_PIPELINE_BIND_POINT_GRAPHICS, 0, 0, 1, &ref, 0, 0, 0, 0 };
    VkSubpassDependency dep = { VK_SUBPASS_EXTERNAL, 0, VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT, VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT, 0, VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT, 0 };
    VkRenderPassCreateInfo rpci = { VK_STRUCTURE_TYPE_RENDER_PASS_CREATE_INFO, 0, 0, 1, &att, 1, &sub, 1, &dep };
    VkRenderPass rp;
    must(vkCreateRenderPass(dev, &rpci, 0, &rp));
    VkImageView views[8];
    VkFramebuffer fbs[8];
    for (uint32_t i = 0; i < count; i++) {
        VkImageViewCreateInfo vci = { VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO, 0, 0, imgs[i], VK_IMAGE_VIEW_TYPE_2D, fmt, { 0 }, { VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1 } };
        must(vkCreateImageView(dev, &vci, 0, &views[i]));
        VkFramebufferCreateInfo fci = { VK_STRUCTURE_TYPE_FRAMEBUFFER_CREATE_INFO, 0, 0, rp, 1, &views[i], ext.width, ext.height, 1 };
        must(vkCreateFramebuffer(dev, &fci, 0, &fbs[i]));
    }

    VkShaderModuleCreateInfo vs = { VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO, 0, 0, sizeof(vert_spv), vert_spv };
    VkShaderModuleCreateInfo fs = { VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO, 0, 0, sizeof(frag_spv), frag_spv };
    VkShaderModule vm, fm;
    must(vkCreateShaderModule(dev, &vs, 0, &vm));
    must(vkCreateShaderModule(dev, &fs, 0, &fm));
    VkPipelineShaderStageCreateInfo stages[2] = { { VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, 0, 0, VK_SHADER_STAGE_VERTEX_BIT, vm, "main", 0 }, { VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, 0, 0, VK_SHADER_STAGE_FRAGMENT_BIT, fm, "main", 0 } };
    // the corners: in memory that the processor writes, every frame
    VkBufferCreateInfo bci = { VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO, 0, 0, sizeof(corners), VK_BUFFER_USAGE_VERTEX_BUFFER_BIT, VK_SHARING_MODE_EXCLUSIVE };
    VkBuffer vb;
    must(vkCreateBuffer(dev, &bci, 0, &vb));
    VkMemoryRequirements req;
    vkGetBufferMemoryRequirements(dev, vb, &req);
    VkPhysicalDeviceMemoryProperties mp;
    vkGetPhysicalDeviceMemoryProperties(phys, &mp);
    uint32_t kind = 0, want = VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT;
    while (kind < mp.memoryTypeCount && !(req.memoryTypeBits >> kind & 1 && (mp.memoryTypes[kind].propertyFlags & want) == want)) kind++;
    if (kind == mp.memoryTypeCount) { say("no memory that the processor can write"); return -1; }
    VkMemoryAllocateInfo mai = { VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, 0, req.size, kind };
    VkDeviceMemory vmem;
    must(vkAllocateMemory(dev, &mai, 0, &vmem));
    must(vkBindBufferMemory(dev, vb, vmem, 0));
    void *mapped;
    must(vkMapMemory(dev, vmem, 0, VK_WHOLE_SIZE, 0, &mapped));
    VkVertexInputBindingDescription bind = { 0, sizeof(float) * 5, VK_VERTEX_INPUT_RATE_VERTEX };
    VkVertexInputAttributeDescription attrs[2] = { { 0, 0, VK_FORMAT_R32G32_SFLOAT, 0 }, { 1, 0, VK_FORMAT_R32G32B32_SFLOAT, sizeof(float) * 2 } };
    VkPipelineVertexInputStateCreateInfo vin = { VK_STRUCTURE_TYPE_PIPELINE_VERTEX_INPUT_STATE_CREATE_INFO, 0, 0, 1, &bind, 2, attrs };
    VkPipelineInputAssemblyStateCreateInfo ia = { VK_STRUCTURE_TYPE_PIPELINE_INPUT_ASSEMBLY_STATE_CREATE_INFO, 0, 0, VK_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST, 0 };
    VkViewport vp = { 0, 0, ext.width, ext.height, 0, 1 };
    VkRect2D sci2 = { { 0, 0 }, ext };
    VkPipelineViewportStateCreateInfo vps = { VK_STRUCTURE_TYPE_PIPELINE_VIEWPORT_STATE_CREATE_INFO, 0, 0, 1, &vp, 1, &sci2 };
    VkPipelineRasterizationStateCreateInfo rs = { VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_STATE_CREATE_INFO, 0, 0, 0, 0, VK_POLYGON_MODE_FILL, VK_CULL_MODE_NONE, VK_FRONT_FACE_CLOCKWISE, 0, 0, 0, 0, 1 };
    VkPipelineMultisampleStateCreateInfo ms = { VK_STRUCTURE_TYPE_PIPELINE_MULTISAMPLE_STATE_CREATE_INFO, 0, 0, VK_SAMPLE_COUNT_1_BIT };
    VkPipelineColorBlendAttachmentState cba = { 0, 0, 0, 0, 0, 0, 0, 0xf };
    VkPipelineColorBlendStateCreateInfo cb = { VK_STRUCTURE_TYPE_PIPELINE_COLOR_BLEND_STATE_CREATE_INFO, 0, 0, 0, 0, 1, &cba };
    VkPipelineLayoutCreateInfo plci = { VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO };
    VkPipelineLayout pl;
    must(vkCreatePipelineLayout(dev, &plci, 0, &pl));
    VkGraphicsPipelineCreateInfo gpci = { VK_STRUCTURE_TYPE_GRAPHICS_PIPELINE_CREATE_INFO, 0, 0, 2, stages, &vin, &ia, 0, &vps, &rs, &ms, 0, &cb, 0, pl, rp, 0 };
    VkPipeline pipe;
    must(vkCreateGraphicsPipelines(dev, 0, 1, &gpci, 0, &pipe));

    VkCommandPoolCreateInfo cpci = { VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO, 0, VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT, fam };
    VkCommandPool pool;
    must(vkCreateCommandPool(dev, &cpci, 0, &pool));
    VkCommandBufferAllocateInfo cbai = { VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO, 0, pool, VK_COMMAND_BUFFER_LEVEL_PRIMARY, 1 };
    VkCommandBuffer cmd;
    must(vkAllocateCommandBuffers(dev, &cbai, &cmd));
    VkSemaphoreCreateInfo semi = { VK_STRUCTURE_TYPE_SEMAPHORE_CREATE_INFO };
    VkSemaphore got, done;
    must(vkCreateSemaphore(dev, &semi, 0, &got));
    must(vkCreateSemaphore(dev, &semi, 0, &done));
    VkFenceCreateInfo fci = { VK_STRUCTURE_TYPE_FENCE_CREATE_INFO, 0, VK_FENCE_CREATE_SIGNALED_BIT };
    VkFence fence;
    must(vkCreateFence(dev, &fci, 0, &fence));

    struct timespec t0, t;
    clock_gettime(CLOCK_MONOTONIC, &t0);
    unsigned frames = 0;
    while (!over && window == win) {
        must(vkWaitForFences(dev, 1, &fence, 1, UINT64_MAX));
        vkResetFences(dev, 1, &fence);
        uint32_t i;
        r = vkAcquireNextImageKHR(dev, sc, UINT64_MAX, got, 0, &i);
        if (r < 0) { say("acquire: %d", r); break; }
        vkResetCommandBuffer(cmd, 0);
        VkCommandBufferBeginInfo bi = { VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO };
        vkBeginCommandBuffer(cmd, &bi);
        VkClearValue clear = { .color = { .float32 = { 0.1f, 0.3f, 0.8f, 1.0f } } };
        VkRenderPassBeginInfo rbi = { VK_STRUCTURE_TYPE_RENDER_PASS_BEGIN_INFO, 0, rp, fbs[i], { { 0, 0 }, ext }, 1, &clear };
        vkCmdBeginRenderPass(cmd, &rbi, VK_SUBPASS_CONTENTS_INLINE);
        vkCmdBindPipeline(cmd, VK_PIPELINE_BIND_POINT_GRAPHICS, pipe);
        // (the fence above says that the card is done with what was there)
        memcpy(mapped, corners, sizeof(corners));
        VkDeviceSize zero = 0;
        vkCmdBindVertexBuffers(cmd, 0, 1, &vb, &zero);
        vkCmdDraw(cmd, 3, 1, 0, 0);
        vkCmdEndRenderPass(cmd);
        vkEndCommandBuffer(cmd);
        VkPipelineStageFlags stage = VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT;
        VkSubmitInfo si = { VK_STRUCTURE_TYPE_SUBMIT_INFO, 0, 1, &got, &stage, 1, &cmd, 1, &done };
        must(vkQueueSubmit(q, 1, &si, fence));
        VkPresentInfoKHR pi = { VK_STRUCTURE_TYPE_PRESENT_INFO_KHR, 0, 1, &done, 1, &sc, &i, 0 };
        r = vkQueuePresentKHR(q, &pi);
        if (r < 0) { say("present: %d", r); break; }
        if (++frames % 60 == 0 || frames == 1) {
            clock_gettime(CLOCK_MONOTONIC, &t);
            double s = (t.tv_sec - t0.tv_sec) + (t.tv_nsec - t0.tv_nsec) / 1e9;
            say("frame %u, %.1f per second", frames, frames / s);
        }
    }
    vkDeviceWaitIdle(dev);
    vkDestroyFence(dev, fence, 0);
    vkDestroySemaphore(dev, got, 0);
    vkDestroySemaphore(dev, done, 0);
    vkDestroyCommandPool(dev, pool, 0);
    vkDestroyPipeline(dev, pipe, 0);
    vkUnmapMemory(dev, vmem);
    vkDestroyBuffer(dev, vb, 0);
    vkFreeMemory(dev, vmem, 0);
    vkDestroyPipelineLayout(dev, pl, 0);
    vkDestroyShaderModule(dev, vm, 0);
    vkDestroyShaderModule(dev, fm, 0);
    for (uint32_t i = 0; i < count; i++) { vkDestroyFramebuffer(dev, fbs[i], 0); vkDestroyImageView(dev, views[i], 0); }
    vkDestroyRenderPass(dev, rp, 0);
    vkDestroySwapchainKHR(dev, sc, 0);
    vkDestroyDevice(dev, 0);
    vkDestroySurfaceKHR(inst, surf, 0);
    vkDestroyInstance(inst, 0);
    say("done after %u frames", frames);
    return 0;
}

static void *run(void *x) { draw((ANativeWindow *)x); return 0; }
static void created(ANativeActivity *a, ANativeWindow *w) { window = w; over = 0; pthread_create(&thread, 0, run, w); }
static void destroyed(ANativeActivity *a, ANativeWindow *w) { over = 1; window = 0; pthread_join(thread, 0); }
JNIEXPORT void ANativeActivity_onCreate(ANativeActivity *a, void *state, size_t size) {
    a->callbacks->onNativeWindowCreated = created;
    a->callbacks->onNativeWindowDestroyed = destroyed;
}
