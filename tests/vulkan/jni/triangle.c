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

/// A compute shader writes 256 numbers into a buffer, which the processor reads back
static int compute(VkDevice dev, VkQueue q, uint32_t fam, const VkPhysicalDeviceMemoryProperties *mp) {
    VkBufferCreateInfo bci = { VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO, 0, 0, 1024, VK_BUFFER_USAGE_STORAGE_BUFFER_BIT, VK_SHARING_MODE_EXCLUSIVE };
    VkBuffer b;
    must(vkCreateBuffer(dev, &bci, 0, &b));
    VkMemoryRequirements req;
    vkGetBufferMemoryRequirements(dev, b, &req);
    uint32_t kind = 0, want = VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT;
    while (!(req.memoryTypeBits >> kind & 1 && (mp->memoryTypes[kind].propertyFlags & want) == want)) kind++;
    VkMemoryAllocateInfo mai = { VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, 0, req.size, kind };
    VkDeviceMemory mem;
    must(vkAllocateMemory(dev, &mai, 0, &mem));
    must(vkBindBufferMemory(dev, b, mem, 0));
    VkDescriptorSetLayoutBinding slot = { 0, VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, 1, VK_SHADER_STAGE_COMPUTE_BIT, 0 };
    VkDescriptorSetLayoutCreateInfo dlci = { VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO, 0, 0, 1, &slot };
    VkDescriptorSetLayout dl;
    must(vkCreateDescriptorSetLayout(dev, &dlci, 0, &dl));
    VkPipelineLayoutCreateInfo plci = { VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO, 0, 0, 1, &dl };
    VkPipelineLayout pl;
    must(vkCreatePipelineLayout(dev, &plci, 0, &pl));
    VkShaderModuleCreateInfo smci = { VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO, 0, 0, sizeof(comp_spv), comp_spv };
    VkShaderModule sm;
    must(vkCreateShaderModule(dev, &smci, 0, &sm));
    VkComputePipelineCreateInfo cpci = { VK_STRUCTURE_TYPE_COMPUTE_PIPELINE_CREATE_INFO, 0, 0, { VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, 0, 0, VK_SHADER_STAGE_COMPUTE_BIT, sm, "main", 0 }, pl };
    VkPipeline pipe;
    must(vkCreateComputePipelines(dev, 0, 1, &cpci, 0, &pipe));
    VkDescriptorPoolSize size = { VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, 1 };
    VkDescriptorPoolCreateInfo dpci = { VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO, 0, 0, 1, 1, &size };
    VkDescriptorPool dpool;
    must(vkCreateDescriptorPool(dev, &dpci, 0, &dpool));
    VkDescriptorSetAllocateInfo dsai = { VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO, 0, dpool, 1, &dl };
    VkDescriptorSet set;
    must(vkAllocateDescriptorSets(dev, &dsai, &set));
    VkDescriptorBufferInfo dbi = { b, 0, VK_WHOLE_SIZE };
    VkWriteDescriptorSet write = { VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, 0, set, 0, 0, 1, VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, 0, &dbi };
    vkUpdateDescriptorSets(dev, 1, &write, 0, 0);
    VkCommandPoolCreateInfo poolci = { VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO, 0, 0, fam };
    VkCommandPool pool;
    must(vkCreateCommandPool(dev, &poolci, 0, &pool));
    VkCommandBufferAllocateInfo cbai = { VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO, 0, pool, VK_COMMAND_BUFFER_LEVEL_PRIMARY, 1 };
    VkCommandBuffer cmd;
    must(vkAllocateCommandBuffers(dev, &cbai, &cmd));
    VkCommandBufferBeginInfo bi = { VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO };
    vkBeginCommandBuffer(cmd, &bi);
    vkCmdBindPipeline(cmd, VK_PIPELINE_BIND_POINT_COMPUTE, pipe);
    vkCmdBindDescriptorSets(cmd, VK_PIPELINE_BIND_POINT_COMPUTE, pl, 0, 1, &set, 0, 0);
    vkCmdDispatch(cmd, 4, 1, 1);
    VkMemoryBarrier bar = { VK_STRUCTURE_TYPE_MEMORY_BARRIER, 0, VK_ACCESS_SHADER_WRITE_BIT, VK_ACCESS_HOST_READ_BIT };
    vkCmdPipelineBarrier(cmd, VK_PIPELINE_STAGE_COMPUTE_SHADER_BIT, VK_PIPELINE_STAGE_HOST_BIT, 0, 1, &bar, 0, 0, 0, 0);
    vkEndCommandBuffer(cmd);
    VkSubmitInfo si = { VK_STRUCTURE_TYPE_SUBMIT_INFO, 0, 0, 0, 0, 1, &cmd, 0, 0 };
    must(vkQueueSubmit(q, 1, &si, 0));
    must(vkQueueWaitIdle(q));
    uint32_t *v, right = 0;
    must(vkMapMemory(dev, mem, 0, VK_WHOLE_SIZE, 0, (void **)&v));
    for (uint32_t i = 0; i < 256; i++) right += v[i] == i * i + 7;
    say("compute: %u of 256 right", right);
    vkUnmapMemory(dev, mem);
    vkDestroyCommandPool(dev, pool, 0);
    vkDestroyDescriptorPool(dev, dpool, 0);
    vkDestroyPipeline(dev, pipe, 0);
    vkDestroyShaderModule(dev, sm, 0);
    vkDestroyPipelineLayout(dev, pl, 0);
    vkDestroyDescriptorSetLayout(dev, dl, 0);
    vkDestroyBuffer(dev, b, 0);
    vkFreeMemory(dev, mem, 0);
    return 0;
}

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
    if (compute(dev, q, fam, &mp)) return -1;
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
    VkCommandPoolCreateInfo cpci = { VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO, 0, VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT, fam };
    VkCommandPool pool;
    must(vkCreateCommandPool(dev, &cpci, 0, &pool));
    VkCommandBufferAllocateInfo cbai = { VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO, 0, pool, VK_COMMAND_BUFFER_LEVEL_PRIMARY, 1 };
    VkCommandBuffer cmd;
    must(vkAllocateCommandBuffers(dev, &cbai, &cmd));
    // a texture in ASTC, which most cards of computers do not know: 8x8 pixels in four blocks of one colour each
    VkPhysicalDeviceFeatures has;
    vkGetPhysicalDeviceFeatures(phys, &has);
    say("ASTC %u", has.textureCompressionASTC_LDR);
    uint8_t blocks[64];
    for (int k = 0; k < 4; k++) {
        static const uint8_t rgb[4][3] = { { 255, 0, 0 }, { 0, 255, 0 }, { 0, 0, 255 }, { 255, 255, 255 } };
        uint8_t *b = blocks + k * 16;
        memcpy(b, "\xfc\xfd\xff\xff\xff\xff\xff\xff", 8);
        for (int c = 0; c < 4; c++) b[8 + c * 2] = b[9 + c * 2] = c < 3 ? rgb[k][c] : 255;
    }
    VkImageCreateInfo tci = { VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO, 0, 0, VK_IMAGE_TYPE_2D, VK_FORMAT_ASTC_4x4_UNORM_BLOCK, { 8, 8, 1 }, 1, 1, VK_SAMPLE_COUNT_1_BIT, VK_IMAGE_TILING_OPTIMAL, VK_IMAGE_USAGE_TRANSFER_DST_BIT | VK_IMAGE_USAGE_SAMPLED_BIT };
    VkImage tex;
    must(vkCreateImage(dev, &tci, 0, &tex));
    VkMemoryRequirements treq;
    vkGetImageMemoryRequirements(dev, tex, &treq);
    uint32_t tkind = 0;
    while (!(treq.memoryTypeBits >> tkind & 1)) tkind++;
    VkMemoryAllocateInfo tmai = { VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, 0, treq.size, tkind };
    VkDeviceMemory tmem;
    must(vkAllocateMemory(dev, &tmai, 0, &tmem));
    must(vkBindImageMemory(dev, tex, tmem, 0));
    VkBufferCreateInfo ubci = { VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO, 0, 0, sizeof(blocks), VK_BUFFER_USAGE_TRANSFER_SRC_BIT, VK_SHARING_MODE_EXCLUSIVE };
    VkBuffer up;
    must(vkCreateBuffer(dev, &ubci, 0, &up));
    VkMemoryRequirements ureq;
    vkGetBufferMemoryRequirements(dev, up, &ureq);
    uint32_t ukind = 0;
    while (!(ureq.memoryTypeBits >> ukind & 1 && (mp.memoryTypes[ukind].propertyFlags & want) == want)) ukind++;
    VkMemoryAllocateInfo umai = { VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, 0, ureq.size, ukind };
    VkDeviceMemory umem;
    must(vkAllocateMemory(dev, &umai, 0, &umem));
    must(vkBindBufferMemory(dev, up, umem, 0));
    VkCommandBufferBeginInfo once = { VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO };
    vkBeginCommandBuffer(cmd, &once);
    VkImageMemoryBarrier to = { VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER, 0, 0, VK_ACCESS_TRANSFER_WRITE_BIT, VK_IMAGE_LAYOUT_UNDEFINED, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, VK_QUEUE_FAMILY_IGNORED, VK_QUEUE_FAMILY_IGNORED, tex, { VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1 } };
    vkCmdPipelineBarrier(cmd, VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT, VK_PIPELINE_STAGE_TRANSFER_BIT, 0, 0, 0, 0, 0, 1, &to);
    VkBufferImageCopy region = { 0, 0, 0, { VK_IMAGE_ASPECT_COLOR_BIT, 0, 0, 1 }, { 0, 0, 0 }, { 8, 8, 1 } };
    vkCmdCopyBufferToImage(cmd, up, tex, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, 1, &region);
    VkImageMemoryBarrier read = to;
    read.srcAccessMask = VK_ACCESS_TRANSFER_WRITE_BIT, read.dstAccessMask = VK_ACCESS_SHADER_READ_BIT;
    read.oldLayout = VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, read.newLayout = VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL;
    vkCmdPipelineBarrier(cmd, VK_PIPELINE_STAGE_TRANSFER_BIT, VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT, 0, 0, 0, 0, 0, 1, &read);
    vkEndCommandBuffer(cmd);
    // the data comes only now, as apps may do it
    void *um;
    must(vkMapMemory(dev, umem, 0, VK_WHOLE_SIZE, 0, &um));
    memcpy(um, blocks, sizeof(blocks));
    vkUnmapMemory(dev, umem);
    VkSubmitInfo usi = { VK_STRUCTURE_TYPE_SUBMIT_INFO, 0, 0, 0, 0, 1, &cmd, 0, 0 };
    must(vkQueueSubmit(q, 1, &usi, 0));
    must(vkQueueWaitIdle(q));
    VkImageViewCreateInfo tvci = { VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO, 0, 0, tex, VK_IMAGE_VIEW_TYPE_2D, VK_FORMAT_ASTC_4x4_UNORM_BLOCK, { 0 }, { VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1 } };
    VkImageView tview;
    must(vkCreateImageView(dev, &tvci, 0, &tview));
    VkSamplerCreateInfo saci = { VK_STRUCTURE_TYPE_SAMPLER_CREATE_INFO };
    VkSampler sampler;
    must(vkCreateSampler(dev, &saci, 0, &sampler));
    VkDescriptorSetLayoutBinding slot = { 0, VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, 1, VK_SHADER_STAGE_FRAGMENT_BIT, 0 };
    VkDescriptorSetLayoutCreateInfo dlci = { VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO, 0, 0, 1, &slot };
    VkDescriptorSetLayout dl;
    must(vkCreateDescriptorSetLayout(dev, &dlci, 0, &dl));
    VkDescriptorPoolSize psize = { VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, 1 };
    VkDescriptorPoolCreateInfo dpci = { VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO, 0, 0, 1, 1, &psize };
    VkDescriptorPool dpool;
    must(vkCreateDescriptorPool(dev, &dpci, 0, &dpool));
    VkDescriptorSetAllocateInfo dsai = { VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO, 0, dpool, 1, &dl };
    VkDescriptorSet set;
    must(vkAllocateDescriptorSets(dev, &dsai, &set));
    VkDescriptorImageInfo dii = { sampler, tview, VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL };
    VkWriteDescriptorSet write = { VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, 0, set, 0, 0, 1, VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, &dii };
    vkUpdateDescriptorSets(dev, 1, &write, 0, 0);

    VkPipelineLayoutCreateInfo plci = { VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO, 0, 0, 1, &dl };
    VkPipelineLayout pl;
    must(vkCreatePipelineLayout(dev, &plci, 0, &pl));
    VkGraphicsPipelineCreateInfo gpci = { VK_STRUCTURE_TYPE_GRAPHICS_PIPELINE_CREATE_INFO, 0, 0, 2, stages, &vin, &ia, 0, &vps, &rs, &ms, 0, &cb, 0, pl, rp, 0 };
    VkPipeline pipe;
    must(vkCreateGraphicsPipelines(dev, 0, 1, &gpci, 0, &pipe));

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
        vkCmdBindDescriptorSets(cmd, VK_PIPELINE_BIND_POINT_GRAPHICS, pl, 0, 1, &set, 0, 0);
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
    vkDestroyDescriptorPool(dev, dpool, 0);
    vkDestroyDescriptorSetLayout(dev, dl, 0);
    vkDestroySampler(dev, sampler, 0);
    vkDestroyImageView(dev, tview, 0);
    vkDestroyImage(dev, tex, 0);
    vkFreeMemory(dev, tmem, 0);
    vkDestroyBuffer(dev, up, 0);
    vkFreeMemory(dev, umem, 0);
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
