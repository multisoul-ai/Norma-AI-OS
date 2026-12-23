import E2EKit

@MainActor
public enum StaffModule {
    public static let manifest = DesktopModule(
        name: "staff",
        scenarioNames: [StaffTraceInput.name, StaffWishHistory.name, StaffKnowledgeMap.name, StaffKnowledgeMap.englishName, StaffHostScheduler.name, StaffHostScheduler.stoppedName, StaffWorkerAutonomy.name, StaffWorkerAutonomy.englishName, StaffWorkerFullAutonomy.name, StaffWorkerFullAutonomy.englishName, StaffKnowledgeMapShowcase.name, StaffWishLifecycle.name, StaffWishLifecycle.radarName, StaffTaskListLayout.name, StaffTaskListLayout.englishName, StaffComposerImages.name, StaffComposerImages.englishName, StaffComposerModelMenu.name, StaffComposerModelMenu.englishName, StaffSkillsAndClear.name, StaffSkillsAndClear.englishName, StaffProposalLayout.name, StaffProposalLayout.englishName, StaffChatStopCopy.name, StaffChatStopCopy.englishName, StaffWorkspaceStreaming.name, StaffWorkspaceStreaming.englishName, StaffWorkflow.name, StaffWorkflow.englishName, StaffOpenCodeDispatch.name, StaffArchive.name, StaffArchive.englishName, StaffProtocolRecovery.name, StaffProtocolRecovery.englishName, StaffAutoDispatch.name, StaffAutoDispatch.englishName, StaffAutoDispatch.ownerName, StaffRichLink.name, StaffToolStepPaths.name, StaffLongReply.name, StaffWithdrawNewCard.name, StaffWithdrawReuse.name],
        visualScenarioNames: [StaffTraceInput.name, StaffWishHistory.name, StaffKnowledgeMap.name, StaffKnowledgeMap.englishName, StaffHostScheduler.name, StaffHostScheduler.stoppedName, StaffWorkerAutonomy.name, StaffWorkerAutonomy.englishName, StaffWorkerFullAutonomy.name, StaffWorkerFullAutonomy.englishName, StaffKnowledgeMapShowcase.name, StaffWishLifecycle.name, StaffWishLifecycle.radarName, StaffTaskListLayout.name, StaffTaskListLayout.englishName, StaffComposerImages.name, StaffComposerImages.englishName, StaffComposerModelMenu.name, StaffComposerModelMenu.englishName, StaffSkillsAndClear.name, StaffSkillsAndClear.englishName, StaffProposalLayout.name, StaffProposalLayout.englishName, StaffChatStopCopy.name, StaffChatStopCopy.englishName, StaffWorkspaceStreaming.name, StaffWorkspaceStreaming.englishName, StaffWorkflow.name, StaffWorkflow.englishName, StaffOpenCodeDispatch.name, StaffArchive.name, StaffArchive.englishName, StaffProtocolRecovery.name, StaffProtocolRecovery.englishName, StaffAutoDispatch.name, StaffAutoDispatch.englishName, StaffAutoDispatch.ownerName, StaffRichLink.name, StaffToolStepPaths.name, StaffLongReply.name, StaffWithdrawNewCard.name, StaffWithdrawReuse.name],
        run: { scenario, session in
            switch scenario {
            case StaffTraceInput.name: try await StaffTraceInput.run(session); return true
            case StaffWishHistory.name: try await StaffWishHistory.run(session); return true
            case StaffHostScheduler.stoppedName: try await StaffKnowledgeMap.run(session, english: true, flow: .stopped); return true
            case StaffHostScheduler.name: try await StaffKnowledgeMap.run(session, flow: .hosted); return true
            case StaffWorkerAutonomy.name: try await StaffKnowledgeMap.run(session, flow: .autonomous); return true
            case StaffWorkerAutonomy.englishName: try await StaffKnowledgeMap.run(session, english: true, flow: .autonomous); return true
            case StaffWorkerFullAutonomy.name: try await StaffKnowledgeMap.run(session, flow: .fullAutonomy); return true
            case StaffWorkerFullAutonomy.englishName: try await StaffKnowledgeMap.run(session, english: true, flow: .fullAutonomy); return true
            case StaffKnowledgeMap.name: try await StaffKnowledgeMap.run(session); return true
            case StaffKnowledgeMap.englishName: try await StaffKnowledgeMap.run(session, english: true); return true
            case StaffKnowledgeMapShowcase.name: try await StaffKnowledgeMapShowcase.run(session); return true
            case StaffWishLifecycle.radarName: try await StaffWishLifecycle.run(session, radar: true); return true
            case StaffWishLifecycle.name: try await StaffWishLifecycle.run(session); return true
            case StaffTaskListLayout.name: try await StaffTaskListLayout.run(session); return true
            case StaffTaskListLayout.englishName: try await StaffTaskListLayout.run(session, english: true); return true
            case StaffComposerImages.name: try await StaffComposerImages.run(session); return true
            case StaffComposerImages.englishName: try await StaffComposerImages.run(session, english: true); return true
            case StaffComposerModelMenu.name: try await StaffComposerModelMenu.run(session); return true
            case StaffComposerModelMenu.englishName: try await StaffComposerModelMenu.run(session, english: true); return true
            case StaffSkillsAndClear.name: try await StaffSkillsAndClear.run(session); return true
            case StaffSkillsAndClear.englishName: try await StaffSkillsAndClear.run(session, english: true); return true
            case StaffProposalLayout.name: try await StaffProposalLayout.run(session); return true
            case StaffProposalLayout.englishName: try await StaffProposalLayout.run(session, english: true); return true
            case StaffWorkflow.name: try await StaffWorkflow.run(session); return true
            case StaffWorkflow.englishName: try await StaffWorkflow.run(session, english: true); return true
            case StaffChatStopCopy.name: try await StaffChatStopCopy.run(session); return true
            case StaffChatStopCopy.englishName: try await StaffChatStopCopy.run(session, english: true); return true
            case StaffWorkspaceStreaming.name: try await StaffWorkspaceStreaming.run(session); return true
            case StaffWorkspaceStreaming.englishName: try await StaffWorkspaceStreaming.run(session, english: true); return true
            case StaffOpenCodeDispatch.name: try await StaffOpenCodeDispatch.run(session); return true
            case StaffProtocolRecovery.name: try await StaffProtocolRecovery.run(session); return true
            case StaffProtocolRecovery.englishName: try await StaffProtocolRecovery.run(session, english: true); return true
            case StaffArchive.name: try await StaffArchive.run(session); return true
            case StaffArchive.englishName: try await StaffArchive.run(session, english: true); return true
            case StaffAutoDispatch.name: try await StaffAutoDispatch.run(session); return true
            case StaffAutoDispatch.englishName: try await StaffAutoDispatch.run(session, english: true); return true
            case StaffAutoDispatch.ownerName: try await StaffAutoDispatch.run(session, ownerRouting: true); return true
            case StaffRichLink.name: try await StaffRichLink.run(session); return true
            case StaffToolStepPaths.name: try await StaffToolStepPaths.run(session); return true
            case StaffLongReply.name: try await StaffLongReply.run(session); return true
            case StaffWithdrawNewCard.name: try await StaffWithdrawNewCard.run(session); return true
            case StaffWithdrawReuse.name: try await StaffWithdrawReuse.run(session); return true
            default: return false
            }
        }
    )
}
