// Copyright (c) Microsoft Corporation. All rights reserved.
// Licensed under the MIT License.

//! Port of `CalculatorManager.h` / `CalculatorManager.cpp`.
//!
//! In C++ `CalculatorManager` *is* the `ICalcDisplay` handed to its three
//! engines (a raw `this` pointer) and forwards to the UI's callback. In Rust
//! that self-reference is split out into a small proxy ([`ManagerDisplay`])
//! that the engines share via `Rc<RefCell<..>>`; it holds the UI callback
//! and the `m_inHistoryItemLoadMode` flag, and gates exactly the two
//! callbacks the C++ manager gates (`SetPrimaryDisplay`,
//! `SetExpressionDisplay`).

use std::cell::RefCell;
use std::rc::Rc;

use ratpack::{CalcResult, NumberFormat, Rational};

use crate::calc_display::{CalcDisplay, CalcDisplayRef, ExpressionToken, HistoryDisplayRef};
use crate::calc_engine::{CalcEngine, Continuation, EngineState, PendingNumber};
use crate::calculator_history::{CalculatorHistory, HistoryItem};
use crate::ccommand::*;
use crate::command::{CalculatorMode, CalculatorPrecision, Command};
use crate::expression_command::{ExpressionCommand, OpndCommand};
use crate::history::E_BOUNDS;
use crate::radix_type::RadixType;
use crate::resource::ResourceProvider;

const MAX_HISTORY_ITEMS: usize = 20;

/// The engine-facing half of `CalculatorManager`'s `ICalcDisplay`
/// implementation.
struct ManagerDisplay {
    display_callback: CalcDisplayRef,
    in_history_item_load_mode: bool,
    /// Extension: see [`CalculatorManager::begin_deferred_display`].
    deferred: Option<DeferredDisplay>,
    /// Extension: see [`CalculatorManager::engine_primary_display`].
    engine_primary: Option<(String, bool)>,
}

/// The display updates held back while displays are deferred: the last
/// primary display, and whether the expression or the memory list changed.
#[derive(Default)]
struct DeferredDisplay {
    primary: Option<(String, bool)>,
    expression: bool,
    memory: bool,
}

impl CalcDisplay for ManagerDisplay {
    /// Used to set the primary display value on ViewModel
    fn set_primary_display(&mut self, display_string: &str, is_error: bool) {
        self.engine_primary = Some((display_string.to_string(), is_error));
        if self.in_history_item_load_mode {
            return;
        }
        if let Some(deferred) = self.deferred.as_mut() {
            deferred.primary = Some((display_string.to_string(), is_error));
            return;
        }
        self.display_callback
            .borrow_mut()
            .set_primary_display(display_string, is_error);
    }

    fn set_is_in_error(&mut self, is_error: bool) {
        self.display_callback.borrow_mut().set_is_in_error(is_error);
    }

    /// Used to set the expression display value on ViewModel
    fn set_expression_display(
        &mut self,
        tokens: &[ExpressionToken],
        commands: &[ExpressionCommand],
    ) {
        if self.in_history_item_load_mode {
            return;
        }
        if let Some(deferred) = self.deferred.as_mut() {
            deferred.expression = true;
            return;
        }
        self.display_callback
            .borrow_mut()
            .set_expression_display(tokens, commands);
    }

    fn set_parenthesis_number(&mut self, parenthesis_count: u32) {
        self.display_callback
            .borrow_mut()
            .set_parenthesis_number(parenthesis_count);
    }

    fn on_no_right_paren_added(&mut self) {
        self.display_callback.borrow_mut().on_no_right_paren_added();
    }

    fn max_digits_reached(&mut self) {
        self.display_callback.borrow_mut().max_digits_reached();
    }

    fn binary_operator_received(&mut self) {
        self.display_callback
            .borrow_mut()
            .binary_operator_received();
    }

    fn on_history_item_added(&mut self, added_item_index: u32) {
        self.display_callback
            .borrow_mut()
            .on_history_item_added(added_item_index);
    }

    fn set_memorized_numbers(&mut self, memorized_numbers: &[String]) {
        self.display_callback
            .borrow_mut()
            .set_memorized_numbers(memorized_numbers);
    }

    fn memory_item_changed(&mut self, index_of_memory: u32) {
        self.display_callback
            .borrow_mut()
            .memory_item_changed(index_of_memory);
    }

    fn input_changed(&mut self) {
        self.display_callback.borrow_mut().input_changed();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EngineSlot {
    Standard,
    Scientific,
    Programmer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HistorySlot {
    Standard,
    Scientific,
}

/// A memory slot (`m_memorizedNumbers` holds a `Rational` each).
///
/// Extension: a restored session's slot is kept as it was written until it
/// is first read (see [`CalculatorManager::memorize_unread`]).
#[derive(Clone, Debug)]
enum MemorySlot {
    Value(Rational),
    Unread(PendingNumber),
}

impl MemorySlot {
    /// The slot's number, worked out now, and kept, if it wasn't yet.
    fn read(&mut self) -> &Rational {
        if let MemorySlot::Unread(number) = self {
            *self = MemorySlot::Value(number.value());
        }
        match self {
            MemorySlot::Value(value) => value,
            MemorySlot::Unread(_) => unreachable!("the slot was just read"),
        }
    }

    /// The slot's number, without keeping it if it had to be worked out.
    fn value(&self) -> Rational {
        match self {
            MemorySlot::Value(value) => value.clone(),
            MemorySlot::Unread(number) => number.value(),
        }
    }
}

/// `CalculationManager::CalculatorManager`.
///
/// Owns the standard / scientific / programmer engines, the memory list and
/// the two history lists. All display updates are delivered synchronously to
/// the [`CalcDisplay`] passed to [`CalculatorManager::new`].
///
/// Methods that could let a C++ exception escape return `CalcResult`; an
/// `Err` carries the same `uint32_t` code the C++ would have thrown, and the
/// manager is left in the same (partially updated) state.
pub struct CalculatorManager {
    display_callback: CalcDisplayRef,
    proxy: Rc<RefCell<ManagerDisplay>>,
    current_calculator_engine: Option<EngineSlot>,
    scientific_calculator_engine: Option<CalcEngine>,
    standard_calculator_engine: Option<CalcEngine>,
    programmer_calculator_engine: Option<CalcEngine>,
    resource_provider: Rc<dyn ResourceProvider>,

    memorized_numbers: Vec<MemorySlot>,
    persisted_primary_value: Rational,
    is_exponential_format: bool,
    current_degree_mode: Command,

    std_history: Rc<RefCell<CalculatorHistory>>,
    sci_history: Rc<RefCell<CalculatorHistory>>,
    history: Option<HistorySlot>,
    /// Extension: see [`CalculatorManager::set_history_suppressed`].
    history_suppressed: bool,
}

impl CalculatorManager {
    const MAXIMUM_MEMORY_SIZE: usize = 100;

    /// `CalculatorManager(ICalcDisplay* displayCallback, IResourceProvider* resourceProvider)`
    pub fn new(
        display_callback: CalcDisplayRef,
        resource_provider: Rc<dyn ResourceProvider>,
    ) -> Self {
        CalcEngine::initial_one_time_only_setup(&*resource_provider);

        let proxy = Rc::new(RefCell::new(ManagerDisplay {
            display_callback: display_callback.clone(),
            in_history_item_load_mode: false,
            deferred: None,
            engine_primary: None,
        }));

        CalculatorManager {
            display_callback,
            proxy,
            current_calculator_engine: None,
            scientific_calculator_engine: None,
            standard_calculator_engine: None,
            programmer_calculator_engine: None,
            resource_provider,
            memorized_numbers: Vec::new(),
            persisted_primary_value: Rational::default(),
            is_exponential_format: false,
            current_degree_mode: Command::CommandNULL,
            std_history: Rc::new(RefCell::new(CalculatorHistory::new(MAX_HISTORY_ITEMS))),
            sci_history: Rc::new(RefCell::new(CalculatorHistory::new(MAX_HISTORY_ITEMS))),
            history: None,
            history_suppressed: false,
        }
    }

    fn engine_display(&self) -> Option<CalcDisplayRef> {
        let d: CalcDisplayRef = self.proxy.clone();
        Some(d)
    }

    /// `m_currentCalculatorEngine` (dereferencing a null engine is a crash in
    /// C++; here it panics).
    fn current_engine(&mut self) -> &mut CalcEngine {
        let slot = self
            .current_calculator_engine
            .expect("CalculatorManager: no current calculator engine (set a mode first)");
        self.engine_mut(slot)
    }

    fn engine_mut(&mut self, slot: EngineSlot) -> &mut CalcEngine {
        let engine = match slot {
            EngineSlot::Standard => self.standard_calculator_engine.as_mut(),
            EngineSlot::Scientific => self.scientific_calculator_engine.as_mut(),
            EngineSlot::Programmer => self.programmer_calculator_engine.as_mut(),
        };
        engine.expect("engine slot without engine")
    }

    fn current_engine_ref(&self) -> Option<&CalcEngine> {
        match self.current_calculator_engine? {
            EngineSlot::Standard => self.standard_calculator_engine.as_ref(),
            EngineSlot::Scientific => self.scientific_calculator_engine.as_ref(),
            EngineSlot::Programmer => self.programmer_calculator_engine.as_ref(),
        }
    }

    fn history_ref(&self) -> Option<&Rc<RefCell<CalculatorHistory>>> {
        match self.history? {
            HistorySlot::Standard => Some(&self.std_history),
            HistorySlot::Scientific => Some(&self.sci_history),
        }
    }

    // ------------------------------------------------------------------
    // ICalcDisplay methods the C++ manager exposes publicly
    // ------------------------------------------------------------------

    pub fn display_paste_error(&mut self) {
        self.current_engine().display_error(
            ratpack::CALC_E_DOMAIN, /*code for "Invalid input" error*/
        );
    }

    fn input_changed(&mut self) {
        self.display_callback.borrow_mut().input_changed();
    }

    fn on_history_item_added(&mut self, added_item_index: u32) {
        self.display_callback
            .borrow_mut()
            .on_history_item_added(added_item_index);
    }

    /// Reset CalculatorManager.
    /// Set the mode to the standard calculator
    /// Set the degree mode as regular degree (as oppose to Rad or Grad)
    /// Clear all the entries and memories
    /// Clear Memory if clearMemory parameter is true.(Default value is true)
    pub fn reset(&mut self, clear_memory: bool) -> CalcResult<()> {
        self.set_standard_mode()?;

        if let Some(engine) = self.scientific_calculator_engine.as_mut() {
            engine.process_command(IDC_CLEAR)?;
            engine.process_command(IDC_DEG)?;

            if self.is_exponential_format {
                self.is_exponential_format = false;
                engine.process_command(IDC_FE)?;
            }
        }
        self.current_degree_mode = Command::CommandDEG;

        if let Some(engine) = self.programmer_calculator_engine.as_mut() {
            engine.process_command(IDC_CLEAR)?;
            engine.process_command(IDC_QWORD)?;
        }

        if clear_memory {
            self.memorized_number_clear_all()?;
        }
        Ok(())
    }

    /// Change the current calculator engine to standard calculator engine.
    pub fn set_standard_mode(&mut self) -> CalcResult<()> {
        if self.standard_calculator_engine.is_none() {
            let history: HistoryDisplayRef = self.std_history.clone();
            self.standard_calculator_engine = Some(CalcEngine::new(
                false, /* Respect Order of Operations */
                false, /* Set to Integer Mode */
                self.resource_provider.clone(),
                self.engine_display(),
                Some(history),
            )?);
        }

        self.current_calculator_engine = Some(EngineSlot::Standard);
        let suppressed = self.history_suppressed;
        self.current_engine().set_history_suppressed(suppressed);
        self.current_engine().process_command(IDC_DEC)?;
        self.current_engine().process_command(IDC_CLEAR)?;
        self.current_engine()
            .change_precision(CalculatorPrecision::StandardModePrecision as i32);
        self.update_max_int_digits();
        self.history = Some(HistorySlot::Standard);
        Ok(())
    }

    /// Change the current calculator engine to scientific calculator engine.
    pub fn set_scientific_mode(&mut self) -> CalcResult<()> {
        if self.scientific_calculator_engine.is_none() {
            let history: HistoryDisplayRef = self.sci_history.clone();
            self.scientific_calculator_engine = Some(CalcEngine::new(
                true,  /* Respect Order of Operations */
                false, /* Set to Integer Mode */
                self.resource_provider.clone(),
                self.engine_display(),
                Some(history),
            )?);
        }

        self.current_calculator_engine = Some(EngineSlot::Scientific);
        let suppressed = self.history_suppressed;
        self.current_engine().set_history_suppressed(suppressed);
        self.current_engine().process_command(IDC_DEC)?;
        self.current_engine().process_command(IDC_CLEAR)?;
        self.current_engine()
            .change_precision(CalculatorPrecision::ScientificModePrecision as i32);
        self.history = Some(HistorySlot::Scientific);
        Ok(())
    }

    /// Change the current calculator engine to programmer calculator engine.
    /// (Like the C++, this does not change which history list is current.)
    pub fn set_programmer_mode(&mut self) -> CalcResult<()> {
        if self.programmer_calculator_engine.is_none() {
            self.programmer_calculator_engine = Some(CalcEngine::new(
                true, /* Respect Order of Operations */
                true, /* Set to Integer Mode */
                self.resource_provider.clone(),
                self.engine_display(),
                None,
            )?);
        }

        self.current_calculator_engine = Some(EngineSlot::Programmer);
        self.current_engine().process_command(IDC_DEC)?;
        self.current_engine().process_command(IDC_CLEAR)?;
        self.current_engine()
            .change_precision(CalculatorPrecision::ProgrammerModePrecision as i32);
        Ok(())
    }

    /// Send command to the Calc Engine
    /// Cast Command Enum to OpCode.
    /// Handle special commands such as mode change and combination of two commands.
    pub fn send_command(&mut self, command: Command) -> CalcResult<()> {
        // When the expression line is cleared, we save the current state, which includes,
        // primary display, memory, and degree mode
        if command == Command::CommandCLEAR
            || command == Command::CommandEQU
            || command == Command::ModeBasic
            || command == Command::ModeScientific
            || command == Command::ModeProgrammer
        {
            match command {
                Command::ModeBasic => self.set_standard_mode()?,
                Command::ModeScientific => self.set_scientific_mode()?,
                Command::ModeProgrammer => self.set_programmer_mode()?,
                _ => self.current_engine().process_command(command.0)?,
            }

            self.input_changed();
            return Ok(());
        }

        if command == Command::CommandDEG
            || command == Command::CommandRAD
            || command == Command::CommandGRAD
        {
            self.current_degree_mode = command;
        }

        let inv_then = |op: Command| Some(op.0);
        let second = match command {
            Command::CommandASIN => inv_then(Command::CommandSIN),
            Command::CommandACOS => inv_then(Command::CommandCOS),
            Command::CommandATAN => inv_then(Command::CommandTAN),
            Command::CommandPOWE => inv_then(Command::CommandLN),
            Command::CommandASINH => inv_then(Command::CommandSINH),
            Command::CommandACOSH => inv_then(Command::CommandCOSH),
            Command::CommandATANH => inv_then(Command::CommandTANH),
            Command::CommandASEC => inv_then(Command::CommandSEC),
            Command::CommandACSC => inv_then(Command::CommandCSC),
            Command::CommandACOT => inv_then(Command::CommandCOT),
            Command::CommandASECH => inv_then(Command::CommandSECH),
            Command::CommandACSCH => inv_then(Command::CommandCSCH),
            Command::CommandACOTH => inv_then(Command::CommandCOTH),
            _ => None,
        };

        match second {
            Some(op) => {
                self.current_engine()
                    .process_command(Command::CommandINV.0)?;
                self.current_engine().process_command(op)?;
            }
            None => {
                if command == Command::CommandFE {
                    self.is_exponential_format = !self.is_exponential_format;
                }
                self.current_engine().process_command(command.0)?;
            }
        }

        self.input_changed();
        Ok(())
    }

    /// Load the persisted value that is saved in memory of CalcEngine
    #[allow(dead_code)]
    fn load_persisted_primary_value(&mut self) -> CalcResult<()> {
        let v = self.persisted_primary_value.clone();
        self.current_engine().set_persisted_mem_object(&v);
        self.current_engine().process_command(IDC_RECALL)?;
        self.input_changed();
        Ok(())
    }

    /// Memorize the current displayed value
    /// Notify the client with new the new memorize value vector
    pub fn memorize_number(&mut self) -> CalcResult<()> {
        if self.current_engine().f_in_error_state() {
            return Ok(());
        }

        self.current_engine().process_command(IDC_STORE)?;

        if let Some(memory_object) = self.current_engine().persisted_mem_object() {
            self.memorized_numbers
                .insert(0, MemorySlot::Value(memory_object));
        }

        if self.memorized_numbers.len() > Self::MAXIMUM_MEMORY_SIZE {
            self.memorized_numbers.truncate(Self::MAXIMUM_MEMORY_SIZE);
        }
        self.set_memorized_numbers_string()
    }

    /// Extension: stores the number being typed in a new memory slot, as
    /// [`memorize_number`] (MS) does, without working it out, for a
    /// restored session, which types each saved slot back: the slot holds
    /// the number as typed ([`CalcEngine::typed_number`]) until it is
    /// first read. Working out a hundred numbers near 10^±9999 and writing
    /// each out again for the list takes 350 million units of
    /// `ratpack::work_done`, a third of a second; a restore that stopped
    /// at a budget instead dropped the slots past it.
    ///
    /// A slot is read, and from then on holds its value as any other, by
    /// what reads that slot (MR, M+, M−, a click on it) or shows the whole
    /// list again (MS, M+ and M−, a mode, radix or word size switch): what
    /// the list is then shown as is each slot written out afresh. The
    /// value doesn't depend on when that is (see [`PendingNumber`]), so the
    /// session goes on as if every slot had been worked out when stored.
    /// The first key that shows the list again pays for working the unread
    /// slots out, besides the writing out of every slot that every such
    /// key pays (a hundred near 10^±9999: 230 million units). Read
    /// together they share the powers of ten they are scaled by
    /// (`ratpack::with_powers_kept`), so that costs 4 million units where
    /// the hundred have one exponent and 21 million where no two do (120
    /// million when each worked its own power out), and the first such key
    /// takes little longer than any later one.
    ///
    /// The entry isn't ended and nothing is displayed, the list neither:
    /// the caller clears the entry and shows the slot as the text it typed.
    /// Returns whether a slot was stored (not in an error, as MS). When no
    /// number is being typed, the value shown is stored, as MS does.
    ///
    /// [`memorize_number`]: Self::memorize_number
    pub fn memorize_unread(&mut self) -> CalcResult<bool> {
        let engine = self.current_engine();
        if engine.f_in_error_state() {
            return Ok(false);
        }
        let slot = match engine.typed_number() {
            Some(number) => MemorySlot::Unread(number),
            None => {
                engine.process_command(IDC_STORE)?;
                match engine.persisted_mem_object() {
                    Some(value) => MemorySlot::Value(value),
                    None => return Ok(false),
                }
            }
        };
        self.insert_unshown(slot);
        Ok(true)
    }

    /// Extension: stores a new memory slot, as [`memorize_unread`] does,
    /// holding a decimal number as the display writes it in e-notation (see
    /// [`CalcEngine::written_number`]), for a restored session: M+ and M−
    /// carry a slot past the four exponent digits a number is typed with,
    /// so such a slot can't be typed back. Like that slot, it is worked out
    /// when it is first read, and not displayed here. Nothing else changes.
    /// Returns whether it was stored (not in Programmer mode, in an error,
    /// or for a number out of `written_number`'s bounds).
    ///
    /// [`memorize_unread`]: Self::memorize_unread
    pub fn memorize_written(
        &mut self,
        negative: bool,
        mantissa: &str,
        exponent_negative: bool,
        exponent: u32,
    ) -> CalcResult<bool> {
        let engine = self.current_engine();
        if engine.f_in_error_state() {
            return Ok(false);
        }
        let Some(number) = engine.written_number(negative, mantissa, exponent_negative, exponent)
        else {
            return Ok(false);
        };
        self.insert_unshown(MemorySlot::Unread(number));
        Ok(true)
    }

    /// A new newest slot, the list kept to its size, and not shown.
    fn insert_unshown(&mut self, slot: MemorySlot) {
        self.memorized_numbers.insert(0, slot);
        self.memorized_numbers.truncate(Self::MAXIMUM_MEMORY_SIZE);
    }

    /// Extension, for tests: how many slots haven't been read since
    /// [`memorize_unread`](Self::memorize_unread) stored them.
    #[doc(hidden)]
    pub fn unread_memory(&self) -> usize {
        self.memorized_numbers
            .iter()
            .filter(|slot| matches!(slot, MemorySlot::Unread(_)))
            .count()
    }

    /// Extension: reads every slot now, showing nothing (what showing the
    /// list begins with; alone, for tests). Read together, the slots share
    /// the powers of ten they are scaled by (`ratpack::with_powers_kept`):
    /// each is the number it would be read as alone.
    #[doc(hidden)]
    pub fn read_memory(&mut self) {
        if self.unread_memory() == 0 {
            return;
        }
        ratpack::with_powers_kept(|| {
            for slot in &mut self.memorized_numbers {
                slot.read();
            }
        });
    }

    /// Recall the memorized number.
    /// The memorized number gets loaded to the primary display
    pub fn memorized_number_load(&mut self, index_of_memory: u32) -> CalcResult<()> {
        if self.current_engine().f_in_error_state() {
            return Ok(());
        }

        self.memorized_number_select(index_of_memory)?;
        self.current_engine().process_command(IDC_RECALL)?;
        self.input_changed();
        Ok(())
    }

    /// Do the addition to the selected memory
    /// It adds primary display value to the selected memory
    /// Notify the client with new the new memorize value vector
    pub fn memorized_number_add(&mut self, index_of_memory: u32) -> CalcResult<()> {
        if self.current_engine().f_in_error_state() {
            return Ok(());
        }

        if self.memorized_numbers.is_empty() {
            self.memorize_number()?;
        } else {
            self.memorized_number_select(index_of_memory)?;
            self.current_engine().process_command(IDC_MPLUS)?;

            self.memorized_number_changed(index_of_memory)?;

            self.set_memorized_numbers_string()?;
        }

        self.display_callback
            .borrow_mut()
            .memory_item_changed(index_of_memory);
        Ok(())
    }

    pub fn memorized_number_clear(&mut self, index_of_memory: u32) {
        if (index_of_memory as usize) < self.memorized_numbers.len() {
            self.memorized_numbers.remove(index_of_memory as usize);
        }
    }

    /// Do the subtraction to the selected memory
    /// It adds primary display value to the selected memory
    /// Notify the client with new the new memorize value vector
    pub fn memorized_number_subtract(&mut self, index_of_memory: u32) -> CalcResult<()> {
        if self.current_engine().f_in_error_state() {
            return Ok(());
        }

        // To add negative of the number on display to the memory -x = x - 2x
        if self.memorized_numbers.is_empty() {
            self.memorize_number()?;
            self.subtract_from_slot(0)?;
            self.subtract_from_slot(0)?;
            self.display_callback
                .borrow_mut()
                .memory_item_changed(index_of_memory);
            Ok(())
        } else {
            self.subtract_from_slot(index_of_memory)
        }
    }

    /// [`memorized_number_subtract`](Self::memorized_number_subtract) from a
    /// memory there is.
    fn subtract_from_slot(&mut self, index_of_memory: u32) -> CalcResult<()> {
        if self.current_engine().f_in_error_state() {
            return Ok(());
        }

        self.memorized_number_select(index_of_memory)?;
        self.current_engine().process_command(IDC_MMINUS)?;

        self.memorized_number_changed(index_of_memory)?;

        self.set_memorized_numbers_string()?;

        self.display_callback
            .borrow_mut()
            .memory_item_changed(index_of_memory);
        Ok(())
    }

    /// Clear all the memorized values
    /// Notify the client with new the new memorize value vector
    pub fn memorized_number_clear_all(&mut self) -> CalcResult<()> {
        self.memorized_numbers.clear();

        self.current_engine().process_command(IDC_MCLEAR)?;
        self.set_memorized_numbers_string()
    }

    /// Helper function that selects a memory from the vector and set it to CCalcEngine
    /// Saved RAT number needs to be copied and passed in, as CCalcEngine destroyed the passed in RAT
    /// (`m_memorizedNumbers.at()` throws `std::out_of_range` in C++; here `Err(E_BOUNDS)`.)
    fn memorized_number_select(&mut self, index_of_memory: u32) -> CalcResult<()> {
        if self.current_engine().f_in_error_state() {
            return Ok(());
        }

        // Extension: a slot restored unread is worked out here, and kept.
        let memory_object = self
            .memorized_numbers
            .get_mut(index_of_memory as usize)
            .ok_or(E_BOUNDS)?
            .read()
            .clone();
        self.current_engine()
            .set_persisted_mem_object(&memory_object);
        Ok(())
    }

    /// Helper function that needs to be executed when memory is modified
    /// When memory is modified, destroy the old RAT and put the new RAT in vector
    fn memorized_number_changed(&mut self, index_of_memory: u32) -> CalcResult<()> {
        if self.current_engine().f_in_error_state() {
            return Ok(());
        }

        if let Some(memory_object) = self.current_engine().persisted_mem_object() {
            let slot = self
                .memorized_numbers
                .get_mut(index_of_memory as usize)
                .ok_or(E_BOUNDS)?;
            *slot = MemorySlot::Value(memory_object);
        }
        Ok(())
    }

    /// `GetHistoryItems()` — the history of the current standard/scientific
    /// mode (empty before any mode was set; C++ dereferences null there).
    pub fn get_history_items(&self) -> Vec<Rc<HistoryItem>> {
        self.history_ref()
            .map(|h| h.borrow().get_history().to_vec())
            .unwrap_or_default()
    }

    /// Extension: the mode whose history [`get_history_items`] returns (in
    /// Programmer mode, that of the mode before it; `None` before any mode
    /// was set).
    ///
    /// [`get_history_items`]: Self::get_history_items
    pub fn history_mode(&self) -> Option<CalculatorMode> {
        self.history.map(|slot| match slot {
            HistorySlot::Standard => CalculatorMode::Standard,
            HistorySlot::Scientific => CalculatorMode::Scientific,
        })
    }

    /// `GetHistoryItems(CalculatorMode mode)`
    pub fn get_history_items_for_mode(&self, mode: CalculatorMode) -> Vec<Rc<HistoryItem>> {
        if mode == CalculatorMode::Standard {
            self.std_history.borrow().get_history().to_vec()
        } else {
            self.sci_history.borrow().get_history().to_vec()
        }
    }

    pub fn set_history_items(&mut self, history_items: &[Rc<HistoryItem>]) {
        for history_item in history_items {
            let index = match self.history_ref() {
                Some(h) => h.borrow_mut().add_item(history_item.clone()),
                None => continue,
            };
            self.on_history_item_added(index);
        }
    }

    pub fn get_history_item(&self, u_idx: u32) -> Option<Rc<HistoryItem>> {
        self.history_ref()
            .and_then(|h| h.borrow().get_history_item(u_idx))
    }

    pub fn remove_history_item(&mut self, u_idx: u32) -> bool {
        self.history_ref()
            .is_some_and(|h| h.borrow_mut().remove_item(u_idx))
    }

    pub fn clear_history(&mut self) {
        if let Some(h) = self.history_ref() {
            h.borrow_mut().clear_history();
        }
    }

    pub fn max_history_size(&self) -> usize {
        self.history_ref()
            .map_or(MAX_HISTORY_ITEMS, |h| h.borrow().max_history_size())
    }

    pub fn set_radix(&mut self, i_radix_type: RadixType) -> CalcResult<()> {
        match i_radix_type {
            RadixType::Hex => self.current_engine().process_command(IDC_HEX)?,
            RadixType::Decimal => self.current_engine().process_command(IDC_DEC)?,
            RadixType::Octal => self.current_engine().process_command(IDC_OCT)?,
            RadixType::Binary => self.current_engine().process_command(IDC_BIN)?,
        }
        self.set_memorized_numbers_string()
    }

    pub fn set_memorized_numbers_string(&mut self) -> CalcResult<()> {
        if let Some(deferred) = self.proxy.borrow_mut().deferred.as_mut() {
            deferred.memory = true;
            return Ok(());
        }
        // Extension: slots restored unread are worked out here, and kept:
        // the list shows each as its value is written out now.
        self.read_memory();
        let mut result_vector: Vec<String> = Vec::new();
        let engine = self
            .current_engine_ref()
            .expect("CalculatorManager: no current calculator engine (set a mode first)");
        for memory_item in &self.memorized_numbers {
            let MemorySlot::Value(memory_item) = memory_item else {
                continue;
            };
            let radix = engine.get_current_radix();
            let string_value = engine.get_string_for_display(memory_item, radix)?;

            if !string_value.is_empty() {
                result_vector.push(engine.group_digits_per_radix(&string_value, radix));
            }
        }
        self.display_callback
            .borrow_mut()
            .set_memorized_numbers(&result_vector);
        Ok(())
    }

    pub fn get_current_degree_mode(&mut self) -> Command {
        if self.current_degree_mode == Command::CommandNULL {
            self.current_degree_mode = Command::CommandDEG;
        }
        self.current_degree_mode
    }

    pub fn get_result_for_radix(
        &mut self,
        radix: u32,
        precision: i32,
        group_digits_per_radix: bool,
    ) -> CalcResult<String> {
        if self.current_calculator_engine.is_some() {
            self.current_engine().get_current_result_for_radix(
                radix,
                precision,
                group_digits_per_radix,
            )
        } else {
            Ok(String::new())
        }
    }

    pub fn set_precision(&mut self, precision: i32) {
        self.current_engine().change_precision(precision);
    }

    pub fn update_max_int_digits(&mut self) {
        self.current_engine().update_max_int_digits();
    }

    pub fn decimal_separator(&self) -> char {
        match self.current_engine_ref() {
            Some(engine) => engine.decimal_separator(),
            None => self
                .resource_provider
                .get_cengine_string("sDecimal")
                .chars()
                .next()
                .unwrap_or('\0'),
        }
    }

    pub fn is_engine_recording(&mut self) -> bool {
        self.current_engine().f_in_recording_state()
    }

    pub fn is_input_empty(&mut self) -> bool {
        self.current_engine().is_input_empty()
    }

    /// Extension: [`is_input_empty`](Self::is_input_empty) without changing
    /// anything (false before a mode is set).
    pub fn is_input_empty_now(&self) -> bool {
        self.current_engine_ref()
            .is_some_and(CalcEngine::is_input_empty)
    }

    pub fn set_in_history_item_load_mode(&mut self, is_history_item_load_mode: bool) {
        self.proxy.borrow_mut().in_history_item_load_mode = is_history_item_load_mode;
    }

    /// Extension: until [`end_deferred_display`](Self::end_deferred_display)
    /// the engines' `SetPrimaryDisplay` and `SetExpressionDisplay` callbacks
    /// and the memory list updates are held back, so replaying a long saved
    /// calculation costs one display update instead of one per command (each
    /// expression update copies the whole expression, each memory update
    /// formats every slot).
    pub fn begin_deferred_display(&mut self) {
        self.proxy.borrow_mut().deferred = Some(DeferredDisplay::default());
    }

    /// Extension: ends [`begin_deferred_display`](Self::begin_deferred_display)
    /// and reports the last primary display held back and, if they changed
    /// meanwhile, the current engine's running expression and the memory
    /// list.
    pub fn end_deferred_display(&mut self) -> CalcResult<()> {
        let Some(deferred) = self.proxy.borrow_mut().deferred.take() else {
            return Ok(());
        };
        if let Some((text, is_error)) = deferred.primary {
            self.proxy.borrow_mut().set_primary_display(&text, is_error);
        }
        if deferred.expression
            && let Some(slot) = self.current_calculator_engine
        {
            self.engine_mut(slot).refresh_expression_display();
        }
        if deferred.memory {
            self.set_memorized_numbers_string()?;
        }
        Ok(())
    }

    /// Extension: the primary display the engines last asked for, and
    /// whether it is an error, including one history item load mode or
    /// deferred display held back (`None` before the first). The view model
    /// shows another value after selecting a History item (the item's
    /// result, while the engine shows the item's last operand) and after a
    /// paste error (only the view model is in error).
    pub fn engine_primary_display(&self) -> Option<(String, bool)> {
        self.proxy.borrow().engine_primary.clone()
    }

    /// Extension: see [`CalcEngine::add_entry_as_percent_result`].
    pub fn add_entry_as_percent_result(&mut self) -> CalcResult<()> {
        self.current_engine().add_entry_as_percent_result()
    }

    /// Extension: see [`CalcEngine::set_carry`].
    pub fn set_carry(&mut self, carry: bool) {
        self.current_engine().set_carry(carry);
    }

    /// Extension, for tests: the current engine's [`CalcEngine::state`]
    /// and the memory slots (as `values`, newest first).
    #[doc(hidden)]
    pub fn state(&self) -> EngineState {
        // A slot not read yet is worked out for this, and stays unread.
        let memory: Vec<Rational> = self
            .memorized_numbers
            .iter()
            .map(MemorySlot::value)
            .collect();
        self.current_engine_ref()
            .map(|e| e.state(&memory))
            .unwrap_or_default()
    }

    /// Extension: puts F-E as `exponential` says, in the current engine
    /// (see [`CalcEngine::set_number_format`]) and in the flag `Reset`
    /// reads, without displaying anything: a restore that switched it to
    /// write an operand in its form can't switch it back with F-E once the
    /// command after the operand has ended in an error.
    pub fn set_exponential_format(&mut self, exponential: bool) {
        self.is_exponential_format = exponential;
        self.current_engine().set_number_format(if exponential {
            NumberFormat::Scientific
        } else {
            NumberFormat::Float
        });
    }

    /// Extension: see [`CalcEngine::set_empty_expression_line`].
    pub fn set_empty_expression_line(&mut self, held: bool) {
        self.current_engine().set_empty_expression_line(held);
    }

    /// Extension: see [`CalcEngine::set_clears_expression`].
    pub fn set_clears_expression(&mut self) {
        self.current_engine().set_clears_expression();
    }

    /// Extension: see [`CalcEngine::set_input_empty`].
    pub fn set_input_empty(&mut self, empty: bool) {
        self.current_engine().set_input_empty(empty);
    }

    /// Extension: see [`CalcEngine::set_left_operand`].
    pub fn set_left_operand(&mut self, operand: &OpndCommand) -> CalcResult<bool> {
        self.current_engine().set_left_operand(operand)
    }

    /// Extension: what a saved session needs besides the display commands
    /// to continue as this one would (see [`CalcEngine::continuation`]).
    pub fn continuation(&self) -> Continuation {
        self.current_engine_ref()
            .map(CalcEngine::continuation)
            .unwrap_or_default()
    }

    /// Extension: while `true`, equations the engines complete are not
    /// added to the history. A session restore replays saved calculations
    /// whose equations are already in the restored history.
    pub fn set_history_suppressed(&mut self, suppressed: bool) {
        self.history_suppressed = suppressed;
        for engine in [
            &mut self.standard_calculator_engine,
            &mut self.scientific_calculator_engine,
            &mut self.programmer_calculator_engine,
        ]
        .into_iter()
        .flatten()
        {
            engine.set_history_suppressed(suppressed);
        }
    }

    pub fn get_display_commands_snapshot(&self) -> Vec<ExpressionCommand> {
        self.current_engine_ref()
            .expect("CalculatorManager: no current calculator engine (set a mode first)")
            .get_history_collector_commands_snapshot()
    }

    /// The UI callback this manager reports to.
    pub fn display_callback(&self) -> &CalcDisplayRef {
        &self.display_callback
    }

    /// The current engine, if a mode has been set (read-only access for UIs
    /// and tests; not part of the C++ public surface).
    pub fn current_calculator_engine(&self) -> Option<&CalcEngine> {
        self.current_engine_ref()
    }
}
