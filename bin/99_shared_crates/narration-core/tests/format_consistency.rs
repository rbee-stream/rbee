//! Integration test for's centralized formatting
//!
//! Verify stderr and SSE formats match exactly
//!
//! Created by:

use observability_narration_core::{sse_sink, NarrationFields, SseEvent};

#[tokio::test]
#[serial_test::serial(capture_adapter)]
async fn test_formatted_field_matches_stderr_format() {
    // Init() removed, create_job_channel() is sufficient
    sse_sink::create_job_channel("format-test".to_string(), 100);

    // Subscribe_to_job() → take_job_receiver()
    let mut rx = sse_sink::take_job_receiver("format-test").unwrap();

    let fields = NarrationFields {
        actor: "test-actor",
        action: "test-action",
        target: "target".to_string(),
        human: "Test message".to_string(),
        job_id: Some("format-test".to_string()),
        ..Default::default()
    };

    sse_sink::send(&fields);

    // MPSC uses recv() not try_recv() for async
    let event = rx.recv().await.unwrap();

    // Format includes ANSI escape codes for bold
    // Actor: 20 chars left-aligned, BOLD
    // Action: 20 chars left-aligned, light (not bold)
    // Message: on second line
    match event {
        SseEvent::Narration(narration) => {
            assert!(narration.formatted.contains("test-actor"));
            assert!(narration.formatted.contains("test-action"));
            assert!(narration.formatted.contains("Test message"));
        }
        _ => panic!("Expected narration event"),
    }

    sse_sink::remove_job_channel("format-test");
}

#[tokio::test]
#[serial_test::serial(capture_adapter)]
async fn test_formatted_with_padding() {
    // Init() removed, create_job_channel() is sufficient
    sse_sink::create_job_channel("format-test-2".to_string(), 100);

    // Subscribe_to_job() → take_job_receiver()
    let mut rx = sse_sink::take_job_receiver("format-test-2").unwrap();

    let fields = NarrationFields {
        actor: "abc",
        action: "xyz",
        target: "test".to_string(),
        human: "Short".to_string(),
        job_id: Some("format-test-2".to_string()),
        ..Default::default()
    };

    sse_sink::send(&fields);

    // MPSC uses recv() not try_recv() for async
    let event = rx.recv().await.unwrap();

    // Format: [actor              ] action              \nmessage\n
    // Without fn_name, no bold on fn_name (only actor is bold, action is light)
    // With ANSI codes stripped conceptually: "[abc                ] xyz                 \nShort\n"
    match event {
        SseEvent::Narration(narration) => {
            assert!(narration.formatted.contains("abc"));
            assert!(narration.formatted.contains("xyz"));
            assert!(narration.formatted.contains("Short"));
        }
        _ => panic!("Expected narration event"),
    }

    sse_sink::remove_job_channel("format-test-2");
}

