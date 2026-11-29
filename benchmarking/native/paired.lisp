(in-package :cl-user)

(defparameter *bench-paired-pairs*
  '(("bank" "0") ("card" "1") ("dart" "2") ("face" "3") ("game" "4")
    ("hand" "5") ("jack" "6") ("king" "7") ("lamb" "8") ("mask" "9")
    ("neck" "0") ("pipe" "1") ("quip" "2") ("rope" "3") ("sock" "4")
    ("tent" "5") ("vent" "6") ("wall" "7") ("xray" "8") ("zinc" "9")))

(defvar *bench-paired-response* nil)
(defvar *bench-paired-window* nil)

(defun bench-paired-record-key (model key)
  (declare (ignore model))
  (setf *bench-paired-response* key))

(defun bench-paired-setup (seed config)
  (declare (ignore config))
  (bench-set-seed seed)
  (add-act-r-command "paired-response" 'bench-paired-record-key
                     "Paired-associate benchmark key output monitor")
  (monitor-act-r-command "output-key" "paired-response"))

(defun bench-paired-block (config)
  (declare (ignore config))
  (let ((reset-started (bench-now-ns)))
    (reset)
    (let ((reset-ns (bench-elapsed-ns reset-started)))
      (setf *bench-paired-window*
            (open-exp-window "Paired-Associate Experiment" :visible nil))
      (install-device *bench-paired-window*)
      (let ((trials nil))
        (dotimes (block 8)
          (let ((pairs (subseq (permute-list (copy-tree *bench-paired-pairs*)) 0 20)))
            (loop for pair in pairs
                  for index from 0
                  do
                  (let ((setup-started (bench-now-ns)))
                    (clear-exp-window *bench-paired-window*)
                    (add-text-to-exp-window *bench-paired-window*
                                            (first pair) :x 150 :y 150)
                    (setf *bench-paired-response* nil)
                    (let ((setup-ns (bench-elapsed-ns setup-started))
                          (run-started (bench-now-ns)))
                      (run-full-time 5.0)
                      (let ((model-time (get-time t)))
                        (clear-exp-window *bench-paired-window*)
                        (add-text-to-exp-window *bench-paired-window*
                                                (second pair) :x 150 :y 150)
                        (run-full-time 5.0)
                        (let ((run-ns (bench-elapsed-ns run-started)))
                          (push
                           (list :reset-ns (if (null trials) reset-ns 0)
                                 :setup-ns setup-ns
                                 :run-ns run-ns
                                 :model-time model-time
                                 :outcome *bench-paired-response*
                                 :problem (first pair)
                                 :expected (second pair)
                                 :block (1+ block)
                                 :index (1+ index))
                           trials))))))))
        (nreverse trials)))))
