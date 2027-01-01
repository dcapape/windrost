//! What those of wifi 7 need of PCI Express. Their rings are like those of the others, in other places,
//! and they count in another way what has been read.

use super::*;

const fn ring_of(at: u32) -> Ring {
    Ring {
        count: R_BE_CH0_TXBD_NUM_V1 + 2 * at,
        turn: R_BE_CH0_TXBD_IDX_V1 + 4 * at,
        place: R_BE_CH0_TXBD_DESA_L_V1 + 8 * at,
        // Here nobody has to say how their notes are shared out.
        share: 0,
    }
}

const fn rings() -> [Ring; RINGS] {
    let mut rings = [const { ring_of(0) }; RINGS];
    let mut at = 1;
    while at < RINGS {
        rings[at] = ring_of(at as u32);
        at += 1;
    }
    rings
}

static RING: [Ring; RINGS] = rings();

impl About {
    pub(super) fn seven(chip: u32) -> Self {
        let received = Arrivals {
            count: R_BE_RXQ0_RXBD_NUM_V1,
            turn: R_BE_RXQ0_RXBD_IDX_V1,
            place: R_BE_RXQ0_RXBD_DESA_L_V1,
            size: RECEIVED,
            notes: RECEIVED_NOTES,
            data: RECEIVED_DATA,
        };
        let reports = Arrivals {
            count: R_BE_RPQ0_RXBD_NUM_V1,
            turn: R_BE_RPQ0_RXBD_IDX_V1,
            place: R_BE_RPQ0_RXBD_DESA_L_V1,
            size: REPORTS,
            notes: REPORTS_NOTES,
            data: REPORTS_DATA,
        };
        Self {
            chip,
            rings: &RING,
            shares: [None; RINGS],
            received,
            reports,
            all: R_BE_HAXI_INIT_CFG1,
            all_bits: B_BE_TXDMA_EN | B_BE_RXDMA_EN,
            stop: R_BE_HAXI_DMA_STOP1,
            stop_bits: USED,
            second_stop: None,
            stop_registers: (R_BE_HAXI_INIT_CFG1, B_BE_STOP_AXI_MST),
            busy: (R_BE_HAXI_DMA_BUSY1, DMA_BUSY1_CHECK_BE),
            second_busy: None,
            third_busy: R_BE_HAXI_DMA_BUSY1,
        }
    }
}

/// The rings of frames, and those that it has and nobody uses.
const USED: u32 = (B_BE_STOP_CH0
    | B_BE_STOP_CH1
    | B_BE_STOP_CH2
    | B_BE_STOP_CH3
    | B_BE_STOP_CH4
    | B_BE_STOP_CH5
    | B_BE_STOP_CH6
    | B_BE_STOP_CH7
    | B_BE_STOP_CH8
    | B_BE_STOP_CH9
    | B_BE_STOP_CH10
    | B_BE_STOP_CH11)
    & B_BE_TX_STOP1_MASK;
const UNUSED: u32 = B_BE_STOP_CH13 | B_BE_STOP_CH14;

impl<S: Slot> Pci<S> {
    /// How long it waits for something before it gives it up.
    fn set_patience_seven(&mut self) -> Result<(), Gone> {
        const SCALE: u32 = PL0_TMR_SCALE_ASIC;
        for at in [
            R_BE_AON_WDT_TMR,
            R_BE_MDIO_WDT_TMR,
            R_BE_LA_MODE_WDT_TMR,
            R_BE_WDT_AR_TMR,
            R_BE_WDT_AW_TMR,
            R_BE_WDT_W_TMR,
            R_BE_WDT_B_TMR,
            R_BE_WDT_R_TMR,
        ] {
            self.write(at, PL0_TMR_ANA_172US / SCALE)?;
        }
        for at in [R_BE_WLAN_WDT_TMR, R_BE_AXIDMA_WDT_TMR] {
            self.write(at, PL0_TMR_MAC_1MS / SCALE)?;
        }
        self.write(R_BE_LOCAL_WDT_TMR, PL0_TMR_AUX_1MS / SCALE)
    }

    /// It adjusts how it hears its link by itself, and does it badly: what it has found is written down,
    /// and it is told to stay there.
    fn keep_link_seven(&mut self) -> Result<(), Gone> {
        const FIRST: u32 = R_RAC_DIRECT_OFFSET_BE_LANE0_G1;
        const BOTH: [u32; 2] = [FIRST, R_RAC_DIRECT_OFFSET_BE_LANE0_G2];
        const fn part(at: u32) -> u32 {
            at * RAC_MULT
        }
        const fn put(mask: u32, value: u32) -> u32 {
            value << mask.trailing_zeros() & mask
        }
        let mut is_kept = true;
        for start in BOTH {
            is_kept &= self.part_of_half(start + part(RAC_ANA09), BAC_OOBS_SEL)? != 0;
        }
        if is_kept {
            return Ok(());
        }
        // It must not sleep meanwhile.
        let sleeps = self.read(R_BE_PCIE_MIX_CFG)?;
        self.write(R_BE_PCIE_MIX_CFG, sleeps & !B_BE_RTK_ASPM_CTRL_MASK)?;
        for start in BOTH {
            self.change_half(start + part(RAC_ANA19), B_PCIE_BIT_RD_SEL, 0)?;
        }
        let away = self.part_of_half(FIRST + part(RAC_ANA1F), OFFSET_CAL_MASK)?;
        for start in BOTH {
            let away = put(MANUAL_LVL_MASK, away);
            self.change_half(start + part(RAC_ANA0B), MANUAL_LVL_MASK, away)?;
            self.change_half(start + part(RAC_ANA0D), OFFSET_CAL_MODE, 0)?;
        }
        for start in BOTH {
            let place = put(ADDR_SEL_MASK, ADDR_SEL_VAL);
            self.change_half(start + part(RAC_ANA0D), 0, BAC_RX_TEST_EN)?;
            self.change_half(start + part(RAC_ANA10), ADDR_SEL_MASK, place)?;
            self.change_half(start + part(RAC_ANA10), B_PCIE_BIT_PINOUT_DIS, 0)?;
            self.change_half(start + part(RAC_ANA19), 0, B_PCIE_BIT_RD_SEL)?;
        }
        let level = self.part_of_half(FIRST + part(RAC_ANA1F), OOBS_LEVEL_MASK)?;
        for start in BOTH {
            let level = put(OOBS_SEN_MASK, level);
            self.change_half(start + part(RAC_ANA03), OOBS_SEN_MASK, level)?;
            self.change_half(start + part(RAC_ANA09), 0, BAC_OOBS_SEL)?;
        }
        self.write(R_BE_PCIE_MIX_CFG, sleeps)
    }

    fn move_all_seven(&mut self, about: &About, moves: bool) -> Result<(), Gone> {
        if !moves {
            return self.change(about.all, about.all_bits, B_BE_STOP_AXI_MST);
        }
        self.change(about.all, B_BE_STOP_AXI_MST, about.all_bits)?;
        self.set_patience_of_reads()
    }

    fn set_patience_of_reads(&mut self) -> Result<(), Gone> {
        const TIME: u32 = 4;
        self.put(
            R_BE_HAXI_MST_WDT_TIMEOUT_SEL_V1,
            B_BE_HAXI_MST_WDT_TIMEOUT_SEL_MASK,
            TIME,
        )
    }

    fn forget_turns_seven(&mut self, about: &About) -> Result<(), Gone> {
        self.write(R_BE_TXBD_RWPTR_CLR1, B_BE_CLR_ALL_IDX_MASK)?;
        self.write(
            R_BE_RXBD_RWPTR_CLR1_V1,
            B_BE_CLR_RXQ0_IDX | B_BE_CLR_RPQ0_IDX,
        )?;
        self.say_all_read(about)
    }

    /// The last thing that has been read of what arrives, and not the next one, is what it wants to
    /// know: at the beginning, the one before the first.
    pub(super) fn say_all_read(&mut self, about: &About) -> Result<(), Gone> {
        for ring in [about.received, about.reports] {
            self.write_half(ring.turn, ring.size - 1)?;
        }
        Ok(())
    }

    /// How much goes at once, and how often it looks.
    fn set_ways_seven(&mut self) -> Result<(), Gone> {
        const ALL: u32 = R_BE_HAXI_INIT_CFG1;
        const WAIT: u32 = MAC_AX_WD_DMA_INTVL_256NS;
        self.put(ALL, B_BE_RXQ_RXBD_MODE_MASK, PCIE_RXBD_NORM)?;
        self.put(ALL, B_BE_MAX_TXDMA_MASK, MAC_AX_TX_BURST_V1_256B)?;
        self.put(ALL, B_BE_MAX_RXDMA_MASK, MAC_AX_RX_BURST_V1_128B)?;
        self.put(ALL, B_BE_CFG_WD_PERIOD_IDLE_MASK, WAIT)?;
        self.put(ALL, B_BE_CFG_WD_PERIOD_ACTIVE_MASK, WAIT)?;
        self.put(
            R_BE_HAXI_EXP_CTRL_V1,
            B_BE_MAX_TAG_NUM_MASK,
            MAC_AX_TAG_NUM_8,
        )
    }

    /// What the electricity of its link asks for.
    fn adjust_seven(&mut self, cut: u8) -> Result<(), Gone> {
        const GATED: u32 = R_BE_SYS_PAGE_CLK_GATED;
        self.change(
            GATED,
            B_BE_PCIE_PRST_DEBUNC_PERIOD_MASK,
            B_BE_SYM_PRST_DEBUNC_SEL,
        )?;
        self.change(R_BE_SYS_PW_CTRL, 0, B_BE_PSUS_OFF_CAPC_EN)?;
        let saves = B_BE_SOP_OFFPOOBS_PC | B_BE_CPHY_AUXCLK_OP | B_BE_CPHY_POWER_READY_CHK;
        self.change(GATED, 0, saves)?;
        let forced =
            B_BE_PCIE_FORCE_IBX_EN | B_BE_PCIE_DIS_L2_RTK_PERST | B_BE_PCIE_DIS_L2__CTRL_LDO_HCI;
        self.change(R_BE_SYS_SDIO_CTRL, forced, 0)?;
        self.change(R_BE_L1_2_CTRL_HCILDO, B_BE_PCIE_DIS_L1_2_CTRL_HCILDO, 0)?;

        self.change(R_BE_PCIE_FRZ_CLK, 0, B_BE_PCIE_EN_AUX_CLK)?;
        self.change(R_BE_PCIE_PS_CTRL, B_BE_CMAC_EXIT_L1_EN, 0)?;
        if u32::from(cut) != CHIP_CAV {
            self.change(R_BE_EFUSE_CTRL_2_V1, 0, B_BE_R_SYM_AUTOLOAD_WITH_PMC_SEL)?;
            self.change(R_BE_PCIE_LAT_CTRL, 0, B_BE_SYM_AUX_CLK_SEL)?;
        }
        self.set_recovery_seven(cut)
    }

    /// From which failures of its link it recovers by itself.
    fn set_recovery_seven(&mut self, cut: u8) -> Result<(), Gone> {
        const MOST: u32 = B_BE_SER_PMU_IMR
            | B_BE_SER_PM_MASTER_IMR
            | B_BE_SER_LTSSM_IMR
            | B_BE_SER_PM_CLK_MASK
            | B_BE_SER_PCLKREQ_ACK_MASK;
        const HOW: u32 = R_BE_SER_PL1_CTRL;
        self.write(R_BE_PL1_DBG_INFO, 0)?;
        let recovers = u32::from(cut) > CHIP_CBV;
        self.change(HOW, B_BE_PL1_SER_PL1_EN, 0)?;
        if recovers {
            match self.until_off(R_BE_REG_PL1_ISR, !0, 1, 1000) {
                // The guide goes on all the same.
                Err(Failure::Silent) => {}
                result => result?,
            }
        }
        self.put(HOW, B_BE_PL1_TIMER_UNIT_MASK, PCIE_SER_TIMER_UNIT)?;
        if !recovers {
            return self.change(R_BE_REG_PL1_MASK, MOST | B_BE_SER_L1SUB_IMR, 0);
        }
        self.change(HOW, 0, B_BE_PL1_SER_PL1_EN)?;
        self.change(R_BE_REG_PL1_MASK, B_BE_SER_L1SUB_IMR, MOST)
    }

    pub(super) fn start_seven(&mut self, about: &About, cut: u8) -> Result<(), Gone> {
        self.keep_link_seven()?;
        self.set_patience_seven()?;
        self.change(R_BE_HCI_OPT_CTRL, 0, BIT_WAKE_CTRL_V1)?;
        self.change(about.stop, 0, B_BE_STOP_WPDMA)?;
        self.move_all_seven(about, false)?;
        self.forget_turns_seven(about)?;
        self.until_off(about.busy.0, about.busy.1, 10, 1000)?;
        let arrives = B_BE_RXQ0_BUSY_V1 | B_BE_RPQ0_BUSY_V1;
        self.until_off(about.third_busy, arrives, 10, 1000)?;
        self.set_ways_seven()?;
        self.set_rings(about)?;
        self.change(about.all, 0, B_BE_SET_BDRAM_BOUND)?;
        self.until_off(about.all, B_BE_SET_BDRAM_BOUND, 50, 500_000)?;
        self.adjust_seven(cut)?;
        // Until its program works, only that of the orders.
        self.change(about.stop, 0, about.stop_bits | UNUSED)?;
        self.change(about.stop, B_BE_STOP_CH12, 0)?;
        self.move_all_seven(about, true)
    }

    pub(super) fn open_seven(&mut self, about: &About) -> Result<(), Gone> {
        self.change(about.all, B_BE_STOP_AXI_MST, 0)?;
        self.set_patience_of_reads()?;
        self.change(about.stop, B_BE_STOP_WPDMA, 0)?;
        self.change(about.stop, about.stop_bits | B_BE_STOP_CH12, UNUSED)
    }

    pub(super) fn close_seven(&mut self, about: &About) -> Result<(), Gone> {
        self.change(R_BE_HCI_OPT_CTRL, BIT_WAKE_CTRL_V1, 0)?;
        if self.read(R_BE_IC_PWR_STATE)? & B_BE_WLMAC_PWR_STE_MASK == 0 {
            return Ok(());
        }
        self.move_all_seven(about, false)?;
        self.forget_turns_seven(about)
    }
}
