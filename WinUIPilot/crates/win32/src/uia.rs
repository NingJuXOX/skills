use crate::{helpers::selector_matches, host::OffScreenHost, Win32Error};
use win_ui_pilot_protocol::{Rect, UiaNode, UiaSelector};
use windows::Win32::{
    Foundation::{POINT, RPC_E_CHANGED_MODE},
    System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED},
    UI::Accessibility::{CUIAutomation, IUIAutomation, IUIAutomationElement},
};

struct Apartment {
    initialized: bool,
}
impl Apartment {
    fn enter() -> Result<Self, Win32Error> {
        let status = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if status == RPC_E_CHANGED_MODE {
            return Ok(Self { initialized: false });
        }
        status.ok()?;
        // S_FALSE also increments COM's initialization count.
        Ok(Self { initialized: true })
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        if self.initialized {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

fn control_name(id: i32) -> String {
    const NAMES: &[&str] = &[
        "Button",
        "Calendar",
        "CheckBox",
        "ComboBox",
        "Edit",
        "Hyperlink",
        "Image",
        "ListItem",
        "List",
        "Menu",
        "MenuBar",
        "MenuItem",
        "ProgressBar",
        "RadioButton",
        "ScrollBar",
        "Slider",
        "Spinner",
        "StatusBar",
        "Tab",
        "TabItem",
        "Text",
        "ToolBar",
        "ToolTip",
        "Tree",
        "TreeItem",
        "Custom",
        "Group",
        "Thumb",
        "DataGrid",
        "DataItem",
        "Document",
        "SplitButton",
        "Window",
        "Pane",
        "Header",
        "HeaderItem",
        "Table",
        "TitleBar",
        "Separator",
        "SemanticZoom",
        "AppBar",
    ];
    id.checked_sub(50000)
        .and_then(|i| NAMES.get(i as usize))
        .map_or_else(|| format!("Unknown({id})"), |s| (*s).into())
}

unsafe fn node(element: &IUIAutomationElement, depth: usize, origin: POINT) -> UiaNode {
    // Providers can invalidate individual properties during traversal; preserve other fields.
    let rect = element.CurrentBoundingRectangle().unwrap_or_default();
    let center_x = (i64::from(rect.left) + i64::from(rect.right)) / 2 - i64::from(origin.x);
    let center_y = (i64::from(rect.top) + i64::from(rect.bottom)) / 2 - i64::from(origin.y);
    UiaNode {
        name: element.CurrentName().map(|s| s.to_string()).unwrap_or_default(),
        automation_id: element.CurrentAutomationId().map(|s| s.to_string()).unwrap_or_default(),
        control_type: control_name(element.CurrentControlType().map(|id| id.0).unwrap_or(0)),
        bounding_rect: Rect { left: rect.left, top: rect.top, right: rect.right, bottom: rect.bottom },
        client_center_x: center_x.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        client_center_y: center_y.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        is_enabled: element.CurrentIsEnabled().map(|b| b.as_bool()).unwrap_or(false),
        depth,
    }
}

impl OffScreenHost {
    pub fn query_uia_tree(&self, max_depth: usize) -> Result<Vec<UiaNode>, Win32Error> {
        self.validate()?;
        let _apartment = Apartment::enter()?;
        unsafe {
            let automation: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
            let root = automation.ElementFromHandle(self.hwnd)?;
            let walker = automation.ControlViewWalker()?;
            let origin = self.client_origin()?;
            let mut nodes = Vec::new();
            let mut pending = vec![(root, 0)];
            while let Some((element, depth)) = pending.pop() {
                nodes.push(node(&element, depth, origin));
                if nodes.len() == 500 {
                    break;
                }
                // One sibling continuation per depth avoids collecting unbounded child lists.
                if depth > 0 {
                    if let Ok(sibling) = walker.GetNextSiblingElement(&element) {
                        pending.push((sibling, depth));
                    }
                }
                if depth < max_depth.min(500) {
                    if let Ok(child) = walker.GetFirstChildElement(&element) {
                        pending.push((child, depth + 1));
                    }
                }
            }
            Ok(nodes)
        }
    }

    pub fn find_uia_element(&self, selector: &UiaSelector) -> Result<Option<UiaNode>, Win32Error> {
        Ok(self
            .query_uia_tree(500)?
            .into_iter()
            .filter(|node| selector_matches(node, selector))
            .nth(selector.index))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_names_are_readable() {
        assert_eq!(control_name(50000), "Button");
        assert_eq!(control_name(50007), "ListItem");
        assert_eq!(control_name(50019), "TabItem");
        assert_eq!(control_name(50032), "Window");
        assert_eq!(control_name(-1), "Unknown(-1)");
    }

    #[test]
    fn com_guard_balances_nested_initialization_and_accepts_existing_mta() {
        let thread = std::thread::spawn(|| {
            let first = Apartment::enter().unwrap();
            let second = Apartment::enter().unwrap();
            assert!(first.initialized && second.initialized);
            drop(second);
            drop(first);
            unsafe {
                use windows::Win32::System::Com::COINIT_MULTITHREADED;
                CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
                let guard = Apartment::enter().unwrap();
                assert!(!guard.initialized);
                drop(guard);
                CoUninitialize();
            }
        });
        thread.join().unwrap();
    }
}
