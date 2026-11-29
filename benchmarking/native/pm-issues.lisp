(in-package :cl-user)

(defparameter *bench-pm-alphabet*
  (loop for ch across "abcdefghijklmnopqrstuvwxyz" collect (string ch)))

(defvar *bench-pm-responses* nil)
(defvar *bench-pm-response-time* nil)
(defvar *bench-pm-window* nil)

(defun bench-pm-record-key (model key)
  (declare (ignore model))
  (when (null *bench-pm-response-time*)
    (setf *bench-pm-response-time* (get-time t)))
  (push (string-downcase (string key)) *bench-pm-responses*))

(defun bench-pm-display (prompt)
  (clear-exp-window *bench-pm-window*)
  (add-text-to-exp-window *bench-pm-window*
                          (string-downcase (string prompt))
                          :x 125 :y 150))

(defun bench-pm-search (items target)
  (if (> (length items) (length target))
      nil
      (loop for start from 0 to (- (length target) (length items))
            thereis (equal items (subseq target start (+ start (length items)))))))

(defun bench-pm-setup (seed config)
  (declare (ignore config))
  (bench-set-seed seed)
  (add-act-r-command "pm-issues-response" 'bench-pm-record-key
                     "Perceptual-motor issues benchmark key output monitor")
  (monitor-act-r-command "output-key" "pm-issues-response")
  (add-act-r-command "pm-issue-display" 'bench-pm-display
                     "Perceptual-motor issues benchmark display command"))

(defun bench-pm-trial (index)
  (let ((reset-started (bench-now-ns)))
    (reset)
    (let* ((reset-ns (bench-elapsed-ns reset-started))
           (setup-started (bench-now-ns))
           (letter (first (permute-list (copy-list *bench-pm-alphabet*))))
           (which (if (zerop (act-r-random 2)) "next" "previous"))
           (delay (+ 1500 (act-r-random 1000))))
      (setf *bench-pm-window* (open-exp-window "Simple task" :visible nil))
      (install-device *bench-pm-window*)
      (add-text-to-exp-window *bench-pm-window* letter :x 130 :y 150)
      (schedule-event-relative delay "pm-issue-display"
                               :params (list (string-upcase which))
                               :time-in-ms t
                               :output 'medium)
      (setf *bench-pm-responses* nil
            *bench-pm-response-time* nil)
      (let ((setup-ns (bench-elapsed-ns setup-started))
            (run-started (bench-now-ns)))
        (run 10.0)
        (let* ((run-ns (bench-elapsed-ns run-started))
               (responses *bench-pm-responses*)
               (correct
                 (and (= (length responses) 2)
                      *bench-pm-response-time*
                      (> *bench-pm-response-time* delay)
                      (string-equal (first responses) letter)
                      (if (string= which "next")
                          (bench-pm-search (reverse responses) *bench-pm-alphabet*)
                          (bench-pm-search responses *bench-pm-alphabet*)))))
          (list :reset-ns reset-ns
                :setup-ns setup-ns
                :run-ns run-ns
                :model-time (get-time t)
                :outcome (if correct t :false)
                :task which
                :letter letter
                :delay delay
                :responses (if responses (copy-list responses) (bench-raw "[]"))
                :response-time *bench-pm-response-time*
                :index (1+ index)))))))

(defun bench-pm-block (config)
  (declare (ignore config))
  (loop for index from 0 below 26 collect (bench-pm-trial index)))
