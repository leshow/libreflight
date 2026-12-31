//! all the text in the ui, one column per language
//!
//! to add one: add its column and static to `ui_text`, a number in `Lang` and an arm in `text`

use std::sync::atomic::{AtomicU8, Ordering};

// a missing translation won't compile
macro_rules! ui_text {
    ($($name:ident: ($en:expr)),+ $(,)?) => { // add ($en:expr, $fr:expr)
        /// all the text in the ui
        pub struct Text {
            $(pub $name: &'static str,)+
        }

        static EN: Text = Text { $($name: $en,)+ };
        // static FR: Text = Text { $($name: $fr,)+ };
    };
}

// names in {} get filled in with `replace`, so they can go anywhere in the sentence
ui_text! {
    // text               english

    // connection
    connecting:           ("connecting..."),
    connected_to:         ("connected to"),
    connect:              ("connect"),
    disconnect:           ("disconnect"),
    disconnected:         ("disconnected"),
    no_boards_found:      ("no boards found"),
    pick_port:            ("pick a port"),
    port:                 ("Port"),
    welcome:              ("Welcome to libreflight"),
    welcome_hint:         ("Plug in your board, then press Connect"),

    // why the connection closed
    cant_open:            ("can't open {path}: {error}"),
    lost_board:           ("lost the board: {error}"),
    no_answer:            ("no answer, is this a libreflight board?"),
    board_busy:           ("board is busy, disarm it and try again"),
    board_stopped:        ("board stopped answering"),
    edit_timed_out:       ("settings edit timed out, verify before retrying"),
    wrong_version:        ("board speaks protocol version {board}, this app needs {app}. update the older one"),

    // tab names, also used as headings
    setup:                ("Setup"),
    sensors:              ("Sensors"),
    receiver:             ("Receiver"),
    motors:               ("Motors"),
    needs_imu:            ("Requires firmware with IMU telemetry"),
    needs_receiver:       ("Requires firmware with receiver telemetry"),

    // shared between tabs
    pause:                ("Pause"),
    resume:               ("Resume"),
    paused:               ("Paused"),
    waiting_telemetry:    ("Waiting for telemetry"),
    roll:                 ("Roll"),
    pitch:                ("Pitch"),
    yaw:                  ("Yaw"),
    throttle:             ("Throttle"),
    on:                   ("On"),
    off:                  ("Off"),
    low:                  ("Low"),
    mid:                  ("Mid"),
    high:                 ("High"),

    // setup
    erase_settings:       ("Erase board settings"),
    erase_warning:        ("Erase both copies of the motor layout, PID gains, rates and throttle limit? Unsaved changes will also be lost."),
    erase_effect:         ("The board will reboot with defaults. Firmware and ESC settings stay intact. Remove props and check motor order before arming."),
    erase_confirm:        ("Erase and reboot"),
    cancel:               ("Cancel"),
    erasing:              ("Erasing and verifying settings. Keep USB connected."),
    erase_rejected:       ("Erase rejected. Stop motor tests and try again."),
    erase_failed:         ("Erase could not be verified. Reconnect and check settings before flight."),
    erased:               ("Board settings erased. Reconnect after reboot to check defaults."),
    board:                ("Board"),
    name:                 ("Name"),
    firmware:             ("Firmware"),
    connection:           ("Connection"),
    protocol:             ("Protocol"),
    setup_rate:           ("USB config / 25 Hz"),
    orientation:          ("Orientation"),
    zero_yaw:             ("Zero yaw"),
    zero_yaw_hint:        ("Set the preview heading only"),
    motors_still_work:    ("Motor setup is still available"),
    relative_yaw:         ("Relative yaw"),
    front:                ("FRONT"),
    target:               ("Target"),
    imu:                  ("IMU"),
    motor_output:         ("Motor output"),
    signal_lost:          ("Signal lost"),
    no_frames:            ("No frames"),
    arming_checks:        ("Arming checks"),
    usb_config:           ("USB config"),
    arming_locked:        ("Arming locked"),
    arm_switch:           ("Arm switch"),
    last_rc_frame:        ("Last RC frame"),

    // sensors
    sensors_rate:         ("1 kHz IMU / 50 Hz preview"),
    imu_starting:         ("Starting IMU"),
    imu_missing:          ("No IMU detected"),
    imu_calibrating:      ("Calibrating gyro, keep still"),
    imu_fault:            ("IMU read failed, retrying"),
    gyroscope:            ("Gyroscope (deg/s)"),
    accelerometer:        ("Accelerometer (g)"),
    acceleration:         ("Acceleration"),
    gyro_bias:            ("Gyro bias (deg/s)"),
    ago:                  ("{age} s ago"),

    // receiver
    waiting_crsf:         ("Waiting for CRSF frames"),
    receiver_lost:        ("Receiver signal lost"),
    last_frame:           ("Last frame {age} ms ago"),
    config_mode:          ("Config mode / arming locked"),
    input_history:        ("Input history (%)"),
    channels:             ("Channels (%)"),
    sticks:               ("Sticks / Mode 2"),
    yaw_throttle:         ("Yaw / Throttle"),
    roll_pitch:           ("Roll / Pitch"),
    arm_switch_on:        ("Arm switch on"),
    arm_switch_off:       ("Arm switch off"),

    // pid tuning
    pid_tuning:           ("PID tuning"),
    needs_pid:            ("Requires firmware with PID settings"),
    pid_units:            ("Rate loop / rad/s"),
    axis:                 ("Axis"),
    kp:                   ("Kp"),
    ki:                   ("Ki"),
    kd:                   ("Kd"),
    i_limit:              ("I limit"),
    level_gain:           ("Level gain"),
    max_tilt:             ("Max tilt (deg)"),
    pid_simulated:        ("PID output / simulated (% of mixer range)"),
    pid_trace:            ("Fixed gyro trace / 500 ms"),
    pid_step:             ("Target pulse {rate} deg/s"),
    pid_p:                ("P / error"),
    pid_i:                ("I / accumulated"),
    pid_d:                ("D / damping"),

    // rates
    rates:                ("Rates"),
    needs_rates:          ("Requires firmware with rate settings"),
    actual_rates:         ("Actual Rates / Acro only"),
    center_rate:          ("Center (deg/s)"),
    max_rate:             ("Max (deg/s)"),
    expo:                 ("Expo (%)"),
    half_stick:           ("Half stick"),
    rates_hint:           ("Center sets sensitivity near neutral. Expo softens the middle of the curve."),
    rates_response:       ("Stick travel (%) / target rate (deg/s)"),
    throttle_limit:       ("Throttle limit"),
    throttle_hint:        ("Scales throttle in Angle and Acro. Idle and stabilization can still spin motors at 0%."),
    firmware_cap:         ("Firmware cap {cap}% / effective limit {limit}%"),

    // shared settings controls
    save_settings:        ("Save to board"),
    revert:               ("Revert"),
    defaults:             ("Defaults"),
    settings_clean:       ("No pending changes"),
    settings_read_only:   ("Preview only. Settings storage disabled."),
    settings_unsaved:     ("Unsaved changes"),
    settings_saved:       ("Settings saved. Reboot to apply."),
    settings_write_failed: ("Save failed. Check settings after reboot."),
    settings_rejected:    ("Save rejected. Stop motor tests and retry."),

    // motors
    stop_all:             ("Stop all"),
    top_view:             ("Top view. Arrows show target rotation."),
    forward:              ("FORWARD"),
    front_left:           ("Front left"),
    front_right:          ("Front right"),
    rear_left:            ("Rear left"),
    rear_right:           ("Rear right"),
    pad:                  ("Pad"),
    cw:                   ("CW"),
    ccw:                  ("CCW"),
    props_in:             ("Props in"),
    props_out:            ("Props out"),
    save_layout:          ("Save layout and yaw"),
    preview_only:         ("Preview only. Layout storage disabled."),
    props_removed:        ("Propellers removed"),
    hold_to_spin:         ("Hold to spin"),
    esc_direction:        ("ESC direction"),
    normal:               ("Normal"),
    reverse:              ("Reverse"),
    save_direction:       ("Save direction to ESC"),
    verify_by_sight:      ("Verify by sight. Motor wiring determines CW or CCW."),
    testing_pad:          ("Testing pad {pad} at idle"),
    stop_sent:            ("Stop sent"),
    sending:              ("Sending..."),
    edit_rejected:        ("Wait for the motor to stop and retry."),
    layout_write_failed:  ("Layout write failed. Check after reboot."),
    layout_saved:         ("Layout saved. Reboot to apply."),
    direction_saved:      ("Save sent. Power cycle and retest."),
    direction_sent:       ("Command sent. Check rotation by sight."),
    unexpected_reply:     ("Unexpected reply. Verify before retrying."),
}

/// languages the ui can be shown in
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Lang {
    En = 0,
    // Fr = 1,
}

// number of the current language, see `Lang`
static LANG: AtomicU8 = AtomicU8::new(Lang::En as u8);

/// switch language, shows up on the next frame
pub fn set_lang(lang: Lang) {
    LANG.store(lang as u8, Ordering::Relaxed);
}

/// the text for the current language
pub fn text() -> &'static Text {
    match LANG.load(Ordering::Relaxed) {
        0 => &EN,
        // 1 => &FR,
        // unknown numbers fall back to english
        _ => &EN,
    }
}
