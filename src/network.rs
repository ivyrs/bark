use crate::dither;
use crate::nm::{self, Link, Network as State};
use crate::theme::{ACCENT, EMPHASIS, MUTED};
use futures::StreamExt;
use futures::channel::mpsc;
use gpui::{
    AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled, Window, div, px, rgb,
};

/// The value after `NET`, and the meter fill when there is a signal to show.
fn network_parts(network: &State) -> (String, Option<f32>) {
    match &network.link {
        Link::Offline => ("OFF".to_owned(), None),
        Link::Wired => ("WIRED".to_owned(), None),
        Link::Wifi { name, strength } => (name.clone(), Some(f32::from(*strength) / 100.0)),
        Link::Other { name } => (name.clone(), None),
    }
}

pub struct NetworkState {
    /// `None` until `NetworkManager` answers, or when it is unavailable.
    pub state: Option<State>,
}

impl NetworkState {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let (sender, mut receiver) = mpsc::unbounded();

        cx.background_spawn(async move {
            if let Err(error) = nm::watch_network(&sender).await {
                eprintln!("network updates stopped: {error}");
            }
        })
        .detach();

        cx.spawn(async move |this, cx| {
            while let Some(state) = receiver.next().await {
                let updated = this.update(cx, |this, cx| {
                    this.state = state;
                    cx.notify();
                });

                if updated.is_err() {
                    return;
                }
            }

            let _ = this.update(cx, |this, cx| {
                this.state = None;
                cx.notify();
            });
        })
        .detach();

        Self { state: None }
    }
}

/// The bar's view of the shared network state.
pub struct Network {
    state: Entity<NetworkState>,
}

impl Network {
    pub fn new(state: Entity<NetworkState>, cx: &mut Context<Self>) -> Self {
        cx.observe(&state, |_, _, cx| cx.notify()).detach();
        Self { state }
    }
}

impl Render for Network {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let row = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(div().text_color(rgb(MUTED)).text_size(px(11.)).child("NET"));

        let Some(state) = &self.state.read(cx).state else {
            return row.child(div().text_color(rgb(MUTED)).child("--"));
        };

        let (value, fill) = network_parts(state);
        let colour = if state.link == Link::Offline {
            MUTED
        } else {
            EMPHASIS
        };

        row.child(
            div()
                .max_w(px(160.))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_color(rgb(colour))
                .child(value),
        )
        .children(fill.map(dither::meter))
        .children(state.vpn.then(|| {
            div()
                .text_color(rgb(ACCENT))
                .text_size(px(11.))
                .child("VPN")
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(link: Link) -> State {
        State {
            link,
            vpn: false,
            wireless: true,
        }
    }

    #[test]
    fn wifi_parts() {
        let wifi = state(Link::Wifi {
            name: "Hydrangea".to_owned(),
            strength: 70,
        });
        let (value, fill) = network_parts(&wifi);
        assert_eq!(value, "Hydrangea");
        assert!(fill.is_some_and(|fill| (fill - 0.7).abs() < 1e-6));
    }

    #[test]
    fn wired_parts() {
        assert_eq!(
            network_parts(&state(Link::Wired)),
            ("WIRED".to_owned(), None)
        );
    }

    #[test]
    fn offline_parts() {
        assert_eq!(
            network_parts(&state(Link::Offline)),
            ("OFF".to_owned(), None)
        );
    }
}
