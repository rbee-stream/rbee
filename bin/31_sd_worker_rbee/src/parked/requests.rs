use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum ImageOperation {
    /// Generate image from text prompt (Stable Diffusion)
    ImageGeneration(ImageGenerationRequest),
    /// Transform image (img2img)
    ImageTransform(ImageTransformRequest),
    /// Inpaint image with mask
    ImageInpaint(ImageInpaintRequest),
}

/// LoRA configuration for image generation
#[derive(Debug, Clone, Deserialize)]
pub struct LoRAConfig {
    /// Path to LoRA .safetensors file
    pub path: String,
    /// Strength multiplier (0.0-1.0, default: 1.0)
    #[serde(default = "default_lora_strength")]
    pub strength: f32,
}

fn default_lora_strength() -> f32 {
    1.0
}

/// Request to generate image from text prompt (Stable Diffusion)
#[derive(Debug, Clone, Deserialize)]
pub struct ImageGenerationRequest {
    /// Hive ID (for routing)
    pub hive_id: String,
    /// Model to use (e.g., "stable-diffusion-v1-5")
    pub model: String,
    /// Text prompt
    pub prompt: String,
    /// Negative prompt (optional)
    #[serde(default)]
    pub negative_prompt: Option<String>,
    /// Number of inference steps (default: 20)
    #[serde(default = "default_steps")]
    pub steps: usize,
    /// Guidance scale (default: 7.5)
    #[serde(default = "default_guidance")]
    pub guidance_scale: f64,
    /// Random seed (optional)
    #[serde(default)]
    pub seed: Option<u64>,
    /// Image width (default: 512)
    #[serde(default = "default_width")]
    pub width: usize,
    /// Image height (default: 512)
    #[serde(default = "default_height")]
    pub height: usize,
    /// LoRA configurations
    #[serde(default)]
    pub loras: Vec<LoRAConfig>,
    /// Specific worker ID (optional, for direct routing)
    pub worker_id: Option<String>,
}

fn default_steps() -> usize { 20 }
fn default_guidance() -> f64 { 7.5 }
fn default_width() -> usize { 512 }
fn default_height() -> usize { 512 }

/// Request to transform image (img2img)
#[derive(Debug, Clone, Deserialize)]
pub struct ImageTransformRequest {
    /// Hive ID (for routing)
    pub hive_id: String,
    /// Model to use
    pub model: String,
    /// Text prompt
    pub prompt: String,
    /// Negative prompt (optional)
    pub negative_prompt: Option<String>,
    /// Number of inference steps
    #[serde(default = "default_steps")]
    pub steps: usize,
    /// Guidance scale
    #[serde(default = "default_guidance")]
    pub guidance_scale: f64,
    /// Random seed (optional)
    pub seed: Option<u64>,
    /// Transformation strength (0.0-1.0)
    #[serde(default = "default_strength")]
    pub strength: f64,
    /// Input image (base64 encoded)
    pub input_image: String,
    /// LoRA configurations
    #[serde(default)]
    pub loras: Vec<LoRAConfig>,
    /// Specific worker ID (optional)
    pub worker_id: Option<String>,
}

fn default_strength() -> f64 { 0.8 }

/// Request to inpaint image
#[derive(Debug, Clone, Deserialize)]
pub struct ImageInpaintRequest {
    /// Hive ID (for routing)
    pub hive_id: String,
    /// Model to use
    pub model: String,
    /// Text prompt
    pub prompt: String,
    /// Negative prompt (optional)
    pub negative_prompt: Option<String>,
    /// Base64-encoded input image
    pub init_image: String,
    /// Base64-encoded mask (white = inpaint, black = keep)
    pub mask_image: String,
    /// Number of inference steps
    #[serde(default = "default_steps")]
    pub steps: usize,
    /// Guidance scale
    #[serde(default = "default_guidance")]
    pub guidance_scale: f64,
    /// Random seed (optional)
    pub seed: Option<u64>,
    /// LoRA configurations
    #[serde(default)]
    pub loras: Vec<LoRAConfig>,
    /// Specific worker ID (optional)
    pub worker_id: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    // Written by the shared contract before the image operations left it.
    #[test]
    fn requests_of_the_shared_contract_still_parse() {
        let ImageOperation::ImageGeneration(req) = parse(
            r#"{"operation":"image_generation","hive_id":"localhost","model":"sd","prompt":"a cat","negative_prompt":"blurry","steps":30,"guidance_scale":6.5,"seed":42,"width":768,"height":640,"loras":[{"path":"/loras/a.safetensors","strength":0.5}],"worker_id":"w1"}"#,
        ) else {
            panic!("not an image generation")
        };
        assert_eq!((req.hive_id.as_str(), req.model.as_str(), req.prompt.as_str()), ("localhost", "sd", "a cat"));
        assert_eq!((req.negative_prompt.as_deref(), req.worker_id.as_deref()), (Some("blurry"), Some("w1")));
        assert_eq!((req.steps, req.guidance_scale, req.seed), (30, 6.5, Some(42)));
        assert_eq!((req.width, req.height), (768, 640));
        assert_eq!((req.loras[0].path.as_str(), req.loras[0].strength), ("/loras/a.safetensors", 0.5));

        let ImageOperation::ImageTransform(req) = parse(
            r#"{"operation":"image_transform","hive_id":"localhost","model":"sd","prompt":"a cat","negative_prompt":"blurry","steps":30,"guidance_scale":6.5,"seed":42,"strength":0.6,"input_image":"aW1n","loras":[{"path":"/loras/a.safetensors","strength":0.5}],"worker_id":"w1"}"#,
        ) else {
            panic!("not an image transform")
        };
        assert_eq!((req.input_image.as_str(), req.strength), ("aW1n", 0.6));
        assert_eq!((req.negative_prompt.as_deref(), req.worker_id.as_deref()), (Some("blurry"), Some("w1")));
        assert_eq!((req.steps, req.guidance_scale, req.seed), (30, 6.5, Some(42)));
        assert_eq!(req.loras.len(), 1);

        let ImageOperation::ImageInpaint(req) = parse(
            r#"{"operation":"image_inpaint","hive_id":"localhost","model":"sd","prompt":"a cat","negative_prompt":"blurry","init_image":"aW1n","mask_image":"bWFzaw==","steps":30,"guidance_scale":6.5,"seed":42,"loras":[{"path":"/loras/a.safetensors","strength":0.5}],"worker_id":"w1"}"#,
        ) else {
            panic!("not an image inpaint")
        };
        assert_eq!((req.init_image.as_str(), req.mask_image.as_str()), ("aW1n", "bWFzaw=="));
        assert_eq!((req.negative_prompt.as_deref(), req.worker_id.as_deref()), (Some("blurry"), Some("w1")));
        assert_eq!((req.steps, req.guidance_scale, req.seed), (30, 6.5, Some(42)));
        assert_eq!(req.loras.len(), 1);
    }

    #[test]
    fn what_a_request_leaves_out_gets_the_same_defaults() {
        let ImageOperation::ImageGeneration(req) =
            parse(r#"{"operation":"image_generation","hive_id":"h","model":"sd","prompt":"p","loras":[{"path":"a"}]}"#)
        else {
            panic!("not an image generation")
        };
        assert_eq!((req.steps, req.guidance_scale, req.width, req.height), (20, 7.5, 512, 512));
        assert_eq!((req.negative_prompt, req.seed, req.worker_id), (None, None, None));
        assert_eq!(req.loras[0].strength, 1.0);

        let ImageOperation::ImageTransform(req) =
            parse(r#"{"operation":"image_transform","hive_id":"h","model":"sd","prompt":"p","input_image":"aW1n"}"#)
        else {
            panic!("not an image transform")
        };
        assert_eq!((req.steps, req.guidance_scale, req.strength), (20, 7.5, 0.8));
        assert_eq!((req.negative_prompt, req.seed, req.worker_id), (None, None, None));
        assert!(req.loras.is_empty());

        let ImageOperation::ImageInpaint(req) = parse(
            r#"{"operation":"image_inpaint","hive_id":"h","model":"sd","prompt":"p","init_image":"aW1n","mask_image":"bWFzaw=="}"#,
        ) else {
            panic!("not an image inpaint")
        };
        assert_eq!((req.steps, req.guidance_scale), (20, 7.5));
        assert_eq!((req.negative_prompt, req.seed, req.worker_id), (None, None, None));
        assert!(req.loras.is_empty());
    }

    fn parse(json: &str) -> ImageOperation {
        serde_json::from_str(json).unwrap()
    }
}
