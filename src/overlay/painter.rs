use ash::vk;

const SHADER: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/panel.spv"));
const HEADER_BYTES: usize = 24;

type Result<T> = std::result::Result<T, vk::Result>;

fn color_blending() -> vk::PipelineColorBlendAttachmentState {
    vk::PipelineColorBlendAttachmentState::default()
        .blend_enable(true)
        .src_color_blend_factor(vk::BlendFactor::ONE)
        .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
        .color_blend_op(vk::BlendOp::ADD)
        .src_alpha_blend_factor(vk::BlendFactor::ONE)
        .dst_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
        .alpha_blend_op(vk::BlendOp::ADD)
        .color_write_mask(vk::ColorComponentFlags::RGBA)
}

fn set_layout(device: &ash::Device) -> Result<vk::DescriptorSetLayout> {
    let bindings = [vk::DescriptorSetLayoutBinding::default()
        .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
        .descriptor_count(1)
        .stage_flags(vk::ShaderStageFlags::FRAGMENT)];
    unsafe { device.create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings), None) }
}

pub fn buffer_bytes(origin: [f32; 2], scale: f32, format: vk::Format, extent: vk::Extent2D, pixels: &[u8]) -> Vec<u8> {
    let encodes_itself = matches!(format, vk::Format::B8G8R8A8_SRGB | vk::Format::R8G8B8A8_SRGB | vk::Format::A8B8G8R8_SRGB_PACK32);
    let mut bytes = Vec::with_capacity(HEADER_BYTES + pixels.len());
    for word in [origin[0].to_bits(), origin[1].to_bits(), scale.to_bits(), encodes_itself as u32, extent.width, extent.height] {
        bytes.extend(word.to_le_bytes());
    }
    bytes.extend(pixels);
    bytes
}

pub struct Source {
    device: ash::Device,
    layout: vk::DescriptorSetLayout,
    pool: vk::DescriptorPool,
    set: vk::DescriptorSet,
}

impl Source {
    pub fn new(device: &ash::Device, buffer: vk::Buffer) -> Result<Self> {
        let mut source = Self { device: device.clone(), layout: set_layout(device)?, pool: vk::DescriptorPool::null(), set: vk::DescriptorSet::null() };
        let sizes = [vk::DescriptorPoolSize::default().ty(vk::DescriptorType::STORAGE_BUFFER).descriptor_count(1)];
        let layouts = [source.layout];
        unsafe {
            source.pool = device.create_descriptor_pool(&vk::DescriptorPoolCreateInfo::default().max_sets(1).pool_sizes(&sizes), None)?;
            source.set = device.allocate_descriptor_sets(&vk::DescriptorSetAllocateInfo::default().descriptor_pool(source.pool).set_layouts(&layouts))?[0];
            let buffers = [vk::DescriptorBufferInfo::default().buffer(buffer).range(vk::WHOLE_SIZE)];
            let write = vk::WriteDescriptorSet::default().dst_set(source.set).descriptor_type(vk::DescriptorType::STORAGE_BUFFER).buffer_info(&buffers);
            device.update_descriptor_sets(&[write], &[]);
        }
        Ok(source)
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        unsafe {
            self.device.destroy_descriptor_pool(self.pool, None);
            self.device.destroy_descriptor_set_layout(self.layout, None);
        }
    }
}

pub struct Painter {
    device: ash::Device,
    set_layout: vk::DescriptorSetLayout,
    layout: vk::PipelineLayout,
    render_pass: vk::RenderPass,
    pipeline: vk::Pipeline,
    views: Vec<vk::ImageView>,
    framebuffers: Vec<vk::Framebuffer>,
    extent: vk::Extent2D,
}

impl Painter {
    pub fn new(device: &ash::Device, format: vk::Format, images: &[vk::Image], extent: vk::Extent2D) -> Result<Self> {
        let mut painter = Self {
            device: device.clone(),
            set_layout: vk::DescriptorSetLayout::null(),
            layout: vk::PipelineLayout::null(),
            render_pass: vk::RenderPass::null(),
            pipeline: vk::Pipeline::null(),
            views: Vec::new(),
            framebuffers: Vec::new(),
            extent,
        };
        painter.set_layout = set_layout(device)?;
        let set_layouts = [painter.set_layout];
        painter.layout = unsafe { device.create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default().set_layouts(&set_layouts), None)? };
        painter.create_render_pass(format)?;
        painter.create_pipeline()?;
        for &image in images {
            painter.add_target(format, image)?;
        }
        Ok(painter)
    }

    fn create_render_pass(&mut self, format: vk::Format) -> Result<()> {
        let attachments = [vk::AttachmentDescription::default()
            .format(format)
            .samples(vk::SampleCountFlags::TYPE_1)
            .load_op(vk::AttachmentLoadOp::LOAD)
            .store_op(vk::AttachmentStoreOp::STORE)
            .initial_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .final_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)];
        let colors = [vk::AttachmentReference::default().layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)];
        let subpasses = [vk::SubpassDescription::default().pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS).color_attachments(&colors)];
        let drawing = vk::AccessFlags::COLOR_ATTACHMENT_READ | vk::AccessFlags::COLOR_ATTACHMENT_WRITE;
        let dependencies = [
            vk::SubpassDependency::default()
                .src_subpass(vk::SUBPASS_EXTERNAL)
                .src_stage_mask(vk::PipelineStageFlags::TRANSFER)
                .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT)
                .dst_access_mask(drawing),
            vk::SubpassDependency::default()
                .dst_subpass(vk::SUBPASS_EXTERNAL)
                .src_stage_mask(vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT)
                .src_access_mask(drawing)
                .dst_stage_mask(vk::PipelineStageFlags::TRANSFER)
                .dst_access_mask(vk::AccessFlags::TRANSFER_WRITE),
        ];
        let info = vk::RenderPassCreateInfo::default().attachments(&attachments).subpasses(&subpasses).dependencies(&dependencies);
        self.render_pass = unsafe { self.device.create_render_pass(&info, None)? };
        Ok(())
    }

    fn create_pipeline(&mut self) -> Result<()> {
        let code: Vec<u32> = SHADER.as_chunks().0.iter().map(|word| u32::from_le_bytes(*word)).collect();
        let module = unsafe { self.device.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&code), None)? };
        let stage = |stage, name| vk::PipelineShaderStageCreateInfo::default().stage(stage).module(module).name(name);
        let stages = [stage(vk::ShaderStageFlags::VERTEX, c"cover"), stage(vk::ShaderStageFlags::FRAGMENT, c"paint")];
        let vertices = vk::PipelineVertexInputStateCreateInfo::default();
        let assembly = vk::PipelineInputAssemblyStateCreateInfo::default().topology(vk::PrimitiveTopology::TRIANGLE_LIST);
        let viewport = vk::PipelineViewportStateCreateInfo::default().viewport_count(1).scissor_count(1);
        let raster = vk::PipelineRasterizationStateCreateInfo::default().line_width(1.0);
        let samples = vk::PipelineMultisampleStateCreateInfo::default().rasterization_samples(vk::SampleCountFlags::TYPE_1);
        let blending = [color_blending()];
        let blending = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blending);
        let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&[vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR]);
        let info = vk::GraphicsPipelineCreateInfo::default()
            .stages(&stages)
            .vertex_input_state(&vertices)
            .input_assembly_state(&assembly)
            .viewport_state(&viewport)
            .rasterization_state(&raster)
            .multisample_state(&samples)
            .color_blend_state(&blending)
            .dynamic_state(&dynamic)
            .layout(self.layout)
            .render_pass(self.render_pass);
        let created = unsafe { self.device.create_graphics_pipelines(vk::PipelineCache::null(), &[info], None) };
        unsafe { self.device.destroy_shader_module(module, None) };
        self.pipeline = created.map_err(|(_, error)| error)?[0];
        Ok(())
    }

    fn add_target(&mut self, format: vk::Format, image: vk::Image) -> Result<()> {
        let range = vk::ImageSubresourceRange::default().aspect_mask(vk::ImageAspectFlags::COLOR).level_count(1).layer_count(1);
        let view = vk::ImageViewCreateInfo::default().image(image).view_type(vk::ImageViewType::TYPE_2D).format(format).subresource_range(range);
        self.views.push(unsafe { self.device.create_image_view(&view, None)? });
        let framebuffer = vk::FramebufferCreateInfo::default()
            .render_pass(self.render_pass)
            .attachments(&self.views[self.views.len() - 1..])
            .width(self.extent.width)
            .height(self.extent.height)
            .layers(1);
        self.framebuffers.push(unsafe { self.device.create_framebuffer(&framebuffer, None)? });
        Ok(())
    }

    pub fn record(&self, commands: vk::CommandBuffer, target: usize, source: &Source, origin: [f32; 2], size: [f32; 2]) {
        let whole = vk::Rect2D::default().extent(self.extent);
        let area = vk::Rect2D {
            offset: vk::Offset2D { x: origin[0].max(0.0) as i32, y: origin[1].max(0.0) as i32 },
            extent: vk::Extent2D {
                width: (size[0].ceil() as u32).min(self.extent.width.saturating_sub(origin[0] as u32)),
                height: (size[1].ceil() as u32).min(self.extent.height.saturating_sub(origin[1] as u32)),
            },
        };
        let viewport = vk::Viewport { x: 0.0, y: 0.0, width: self.extent.width as f32, height: self.extent.height as f32, min_depth: 0.0, max_depth: 1.0 };
        let pass = vk::RenderPassBeginInfo::default().render_pass(self.render_pass).framebuffer(self.framebuffers[target]).render_area(whole);
        unsafe {
            self.device.cmd_begin_render_pass(commands, &pass, vk::SubpassContents::INLINE);
            self.device.cmd_bind_pipeline(commands, vk::PipelineBindPoint::GRAPHICS, self.pipeline);
            self.device.cmd_set_viewport(commands, 0, &[viewport]);
            self.device.cmd_set_scissor(commands, 0, &[area]);
            self.device.cmd_bind_descriptor_sets(commands, vk::PipelineBindPoint::GRAPHICS, self.layout, 0, &[source.set], &[]);
            self.device.cmd_draw(commands, 3, 1, 0, 0);
            self.device.cmd_end_render_pass(commands);
        }
    }
}

impl Drop for Painter {
    fn drop(&mut self) {
        unsafe {
            for &framebuffer in &self.framebuffers {
                self.device.destroy_framebuffer(framebuffer, None);
            }
            for &view in &self.views {
                self.device.destroy_image_view(view, None);
            }
            self.device.destroy_pipeline(self.pipeline, None);
            self.device.destroy_render_pass(self.render_pass, None);
            self.device.destroy_pipeline_layout(self.layout, None);
            self.device.destroy_descriptor_set_layout(self.set_layout, None);
        }
    }
}
