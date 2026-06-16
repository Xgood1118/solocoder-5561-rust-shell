use crate::ast::{Job, JobStatus};
use nix::sys::signal::{kill, Signal};
use nix::unistd::Pid;
use std::collections::HashMap;

pub struct JobManager {
    jobs: HashMap<usize, Job>,
    next_id: usize,
}

impl JobManager {
    pub fn new() -> Self {
        JobManager {
            jobs: HashMap::new(),
            next_id: 1,
        }
    }

    pub fn add_job(&mut self, pid: i32, cmd: String, foreground: bool) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        let job = Job {
            id,
            pid,
            cmd,
            status: JobStatus::Running,
            foreground,
        };
        self.jobs.insert(id, job);
        id
    }

    pub fn get_job(&self, id: usize) -> Option<&Job> {
        self.jobs.get(&id)
    }

    pub fn get_job_by_pid(&self, pid: i32) -> Option<&Job> {
        self.jobs.values().find(|j| j.pid == pid)
    }

    pub fn get_foreground_job(&self) -> Option<&Job> {
        self.jobs.values().find(|j| j.foreground)
    }

    pub fn update_job_status(&mut self, pid: i32, status: JobStatus) {
        if let Some(job) = self.jobs.values_mut().find(|j| j.pid == pid) {
            job.status = status.clone();
            if status == JobStatus::Done || status == JobStatus::Killed {
                if !job.foreground {
                    eprintln!("[{}] {}  {}  {}", job.id, job.status_str(), job.pid, job.cmd);
                }
            }
        }
    }

    pub fn remove_job(&mut self, id: usize) {
        self.jobs.remove(&id);
    }

    pub fn list_jobs(&self) -> Vec<&Job> {
        let mut jobs: Vec<&Job> = self.jobs.values().collect();
        jobs.sort_by_key(|j| j.id);
        jobs
    }

    pub fn bring_to_foreground(&mut self, id: usize) -> Result<(), String> {
        let job = self
            .jobs
            .get_mut(&id)
            .ok_or_else(|| format!("No such job: {}", id))?;

        job.foreground = true;
        job.status = JobStatus::Running;

        kill(Pid::from_raw(job.pid), Signal::SIGCONT)
            .map_err(|e| format!("Failed to send SIGCONT: {}", e))?;

        Ok(())
    }

    pub fn send_to_background(&mut self, id: usize) -> Result<(), String> {
        let job = self
            .jobs
            .get_mut(&id)
            .ok_or_else(|| format!("No such job: {}", id))?;

        job.foreground = false;
        job.status = JobStatus::Running;

        kill(Pid::from_raw(job.pid), Signal::SIGCONT)
            .map_err(|e| format!("Failed to send SIGCONT: {}", e))?;

        Ok(())
    }

    pub fn kill_job(&mut self, id: usize, signal: Signal) -> Result<(), String> {
        let job = self
            .jobs
            .get(&id)
            .ok_or_else(|| format!("No such job: {}", id))?;

        kill(Pid::from_raw(job.pid), signal)
            .map_err(|e| format!("Failed to send signal: {}", e))?;

        Ok(())
    }

    pub fn cleanup_completed_jobs(&mut self) {
        let completed: Vec<usize> = self
            .jobs
            .iter()
            .filter(|(_, j)| matches!(j.status, JobStatus::Done | JobStatus::Killed))
            .map(|(id, _)| *id)
            .collect();

        for id in completed {
            self.jobs.remove(&id);
        }
    }
}

impl Job {
    pub fn status_str(&self) -> &'static str {
        match self.status {
            JobStatus::Running => "Running",
            JobStatus::Stopped => "Stopped",
            JobStatus::Done => "Done",
            JobStatus::Killed => "Killed",
        }
    }
}
