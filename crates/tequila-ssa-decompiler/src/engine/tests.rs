use super::*;

mod turns_tests;

struct NoBook;

impl Samplers for NoBook {
    fn slot(&self, _: &Sampler, _: bool) -> Result<u32, &'static str> {
        Err("no slot")
    }
}

const CARD: Card = Card { driver: Driver::Amd, lanes: (32, 64), fused_by_name: false, last_view: None, points_cut: false, savings: Savings::ALL };

#[test]
fn what_is_no_container_stops_by_a_name_that_stays() {
    let request = Request { container: b"no container", card: CARD, samplers: &NoBook, form: Form::Plain, without: Effects::ALL, tune: None };
    let stopped = translate(&request, &mut Writer::default()).unwrap_err();
    assert_eq!(stopped.name, "shader-read-container");
    assert!(stopped.to_string().starts_with("shader-read-container: not read: "));
}

#[test]
fn each_driver_gets_the_forms_it_knows() {
    let of = |driver| Card { driver, ..CARD }.options();
    assert_eq!([Driver::Amd, Driver::Radv, Driver::Other].map(|d| of(d).waves.name_32), [true, true, false]);
}

#[test]
fn only_nvidias_driver_gets_the_forms_for_its_faults() {
    let of = |driver| Card { driver, ..CARD }.options();
    assert_eq!([Driver::Amd, Driver::Radv, Driver::Other].map(|d| of(d).faults), [Faults::NONE; 3]);
    let ours = of(Driver::Nvidia);
    assert_eq!(ours, Options { faults: Faults::NVIDIA, ..of(Driver::Other) });
}

/// Intel's gets the one its own guide names, and no form made for another card.
#[test]
fn intels_driver_gets_every_lane_to_every_meeting_and_nothing_else() {
    let of = |driver, points_cut| Card { driver, points_cut, ..CARD }.options();
    assert_eq!(of(Driver::Intel, false), Options { faults: Faults::INTEL, ..of(Driver::Other, false) });
    assert_eq!(Faults::INTEL, Faults { meets_all: true, ..Faults::NONE });
    assert_eq!(of(Driver::Intel, true).faults, Faults { points_cut: true, ..Faults::INTEL });
}

/// NVIDIA's card does it whatever the device says.
#[test]
fn a_device_that_cuts_the_place_of_a_point_sample_gets_that_form_alone() {
    let of = |driver, points_cut| Card { driver, points_cut, ..CARD }.options().faults;
    assert_eq!([Driver::Amd, Driver::Radv, Driver::Other].map(|d| of(d, true)), [Faults { points_cut: true, ..Faults::NONE }; 3]);
    assert_eq!([false, true].map(|cuts| of(Driver::Nvidia, cuts)), [Faults::NVIDIA; 2]);
}

#[test]
fn an_effect_that_is_not_found_stops_by_name() {
    let mut p = forms::without_lines(Stage::Vertex, Interface::default());
    assert_eq!(leave_out(&mut p, Effects::NONE), Ok(()));
    let stopped = leave_out(&mut p, Effects { vignette: true, ..Effects::NONE }).unwrap_err();
    assert_eq!(stopped.name, "shader-effect-not-found");
}
